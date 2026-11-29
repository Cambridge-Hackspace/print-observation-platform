//! "I've cleared the bed" at the kiosk (#47): a member signed in there, or
//! only an admin as `[kiosk] bed_cleared_by` says, clears what POP thinks is
//! on a printer's bed (#36), and it is audited.

use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_printers::{Job, PrinterState, PrinterStatus};
use pop_server::{
    AppState,
    api::{Role, TowerPrinter},
    assets::Embedded,
    audit::Actor,
    config::{Access, BedClearedBy, Kiosk},
    db, router,
    users::{self, NewAccount},
};
use serde_json::Value;
use sqlx::SqlitePool;
use tower::ServiceExt;

/// Inside the space: a configured network with a kiosk checked in from it.
const LOCAL: &str = "192.168.1.40:5000";
const REMOTE: &str = "203.0.113.9:5000";

fn printer(id: &str, name: &str, status: PrinterStatus) -> TowerPrinter {
    TowerPrinter {
        id: id.into(),
        name: name.into(),
        state: PrinterState {
            status,
            ..PrinterState::offline()
        },
        watched: true,
        materials: vec![],
        training: None,
        camera: false,
        on_bed: None,
        line: None,
        drawing: None,
    }
}

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    state: AppState,
    app: Router,
    grace: String,
    ada: String,
    _tower: tokio::sync::watch::Sender<Vec<TowerPrinter>>,
}

async fn pop(by: BedClearedBy) -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let account = |role, username: &'static str| {
        let db = db.clone();
        async move {
            let u = users::create(
                &db,
                NewAccount {
                    username,
                    name: username,
                    role,
                    password: "a long enough password",
                },
                &Actor::command_line(),
            )
            .await
            .unwrap();
            let t = users::start_session(&db, &u, false).await.unwrap();
            format!("pop_session={t}")
        }
    };
    let grace = account(Role::Member, "grace").await;
    let ada = account(Role::Admin, "ada").await;
    let (tx, rx) = tokio::sync::watch::channel(vec![
        printer("voron", "Voron 2.4", PrinterStatus::Done),
        printer("x1", "X1 Carbon", PrinterStatus::Printing),
    ]);
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_access(Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_kiosk(Kiosk {
            bed_cleared_by: by,
            ..Kiosk::default()
        })
        .with_tower(rx);
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        Instant::now() - Duration::from_secs(5),
    );
    let job = |name: &str| PrinterState {
        status: PrinterStatus::Done,
        job: Some(Job {
            name: name.into(),
            owner: Some("Sam Lee".into()),
        }),
        ..PrinterState::offline()
    };
    state
        .beds
        .observe("voron", &job("gear_housing.gcode"))
        .await
        .unwrap();
    state
        .beds
        .observe("x1", &job("bracket.gcode"))
        .await
        .unwrap();
    Pop {
        app: router(state.clone()),
        state,
        _dir: dir,
        db,
        grace,
        ada,
        _tower: tx,
    }
}

impl Pop {
    async fn clear(&self, printer: &str, cookie: &str, from: &str) -> (StatusCode, Value) {
        let mut req = Request::post(format!("/api/printers/{printer}/bed-cleared"))
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn on_bed(&self, printer: &str) -> bool {
        self.state.beds.on_bed(printer).await.unwrap().is_some()
    }

    async fn audit(&self) -> Vec<(Option<String>, String)> {
        sqlx::query_as("SELECT actor_name, summary FROM audit WHERE kind = 'bed_cleared'")
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_member_at_the_kiosk_says_the_bed_is_cleared() {
    let pop = pop(BedClearedBy::Member).await;
    // From outside the space, a member may not: it is the kiosk's to say.
    let (code, body) = pop.clear("voron", &pop.grace, REMOTE).await;
    assert_eq!(code, StatusCode::FORBIDDEN, "{body}");
    assert!(pop.on_bed("voron").await);

    let (code, body) = pop.clear("voron", &pop.grace, LOCAL).await;
    assert_eq!(code, StatusCode::NO_CONTENT, "{body}");
    assert!(!pop.on_bed("voron").await);
    assert_eq!(
        pop.audit().await,
        [(
            Some("grace".into()),
            "grace cleared Voron 2.4's bed of \"gear_housing.gcode\"".into()
        )]
    );
    // Said again, there is nothing to clear.
    let (code, body) = pop.clear("voron", &pop.grace, LOCAL).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "Voron 2.4's bed is clear already.");
    assert_eq!(pop.audit().await.len(), 1);
}

#[tokio::test]
async fn a_printing_printer_or_one_not_on_the_tower_is_not_cleared() {
    let pop = pop(BedClearedBy::Member).await;
    let (code, body) = pop.clear("x1", &pop.grace, LOCAL).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "X1 Carbon is printing: its bed has that print on it."
    );
    assert!(pop.on_bed("x1").await);
    let (code, body) = pop.clear("oak", &pop.grace, LOCAL).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{body}");
    assert!(pop.audit().await.is_empty());
}

#[tokio::test]
async fn where_only_an_admin_may_a_member_is_told_to_ask_one() {
    let pop = pop(BedClearedBy::Admin).await;
    let (code, body) = pop.clear("voron", &pop.grace, LOCAL).await;
    assert_eq!(code, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        body["error"],
        "Here, only an admin can say a bed is cleared. Ask one to check it."
    );
    assert!(pop.on_bed("voron").await);
    let (code, body) = pop.clear("voron", &pop.ada, LOCAL).await;
    assert_eq!(code, StatusCode::NO_CONTENT, "{body}");
    assert!(!pop.on_bed("voron").await);
    assert_eq!(pop.audit().await[0].0.as_deref(), Some("ada"));
}

#[tokio::test]
async fn the_desks_setting_over_the_files_is_in_effect_at_once() {
    // #89: the file says any member; an admin says, on the desk, admins only.
    let pop = pop(BedClearedBy::Member).await;
    let mut req = Request::put("/api/admin/settings/kiosk.bed_cleared_by")
        .header(header::COOKIE, &pop.ada)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"value":"admin"}"#))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    assert_eq!(
        pop.app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    let (code, body) = pop.clear("voron", &pop.grace, LOCAL).await;
    assert_eq!(code, StatusCode::FORBIDDEN, "{body}");
    assert!(pop.on_bed("voron").await);
    let (code, _) = pop.clear("voron", &pop.ada, LOCAL).await;
    assert_eq!(code, StatusCode::NO_CONTENT);
}
