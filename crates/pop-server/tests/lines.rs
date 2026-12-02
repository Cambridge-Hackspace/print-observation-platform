//! Waiting in line for a busy printer (#46): first come, first served; the
//! first in line has their turn when the printer frees up, and the group is
//! told; a turn that runs out passes to the next. Sending past someone's
//! turn is refused in tests/send.rs.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, State},
    http::{Method, Request, StatusCode, header},
    routing::post,
};
use http_body_util::BodyExt;
use pop_printers::{PrinterState, PrinterStatus};
use pop_server::{
    AppState,
    api::{Role, TowerPrinter},
    assets::Embedded,
    audit::Actor,
    db,
    line::{Given, Lines, spawn},
    notify::{self, WEBHOOK},
    router,
    secrets::Secrets,
    users::{self, NewAccount},
};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::watch;
use tower::ServiceExt;

const KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

fn printer(status: PrinterStatus) -> TowerPrinter {
    TowerPrinter {
        id: "voron".into(),
        name: "Voron 2.4".into(),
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

#[derive(Clone, Default)]
struct Discord(Arc<Mutex<Vec<Value>>>);

impl Discord {
    async fn start() -> (Self, String) {
        let d = Discord::default();
        let app = Router::new()
            .route(
                "/api/webhooks/{id}/{token}",
                post(|State(d): State<Discord>, body: String| async move {
                    d.0.lock()
                        .unwrap()
                        .push(serde_json::from_str(&body).unwrap());
                    StatusCode::NO_CONTENT
                }),
            )
            .with_state(d.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (
            d,
            format!("http://{addr}/api/webhooks/1234567890123/fake-token-abcd"),
        )
    }

    fn texts(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|v| v["content"].as_str().unwrap().to_owned())
            .collect()
    }
}

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    app: Router,
    lines: Lines,
    tower: watch::Sender<Vec<TowerPrinter>>,
    grace: (i64, String),
    alan: (i64, String),
}

async fn pop() -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let account = |username: &'static str| {
        let db = db.clone();
        async move {
            let u = users::create(
                &db,
                NewAccount {
                    username,
                    name: if username == "grace" {
                        "Grace Hopper"
                    } else {
                        "Alan Turing"
                    },
                    role: Role::Member,
                    password: "a long enough password",
                },
                &Actor::command_line(),
            )
            .await
            .unwrap();
            let t = users::start_session(&db, &u, false).await.unwrap();
            (u.id, format!("pop_session={t}"))
        }
    };
    let grace = account("grace").await;
    let alan = account("alan").await;
    let (tower, rx) = watch::channel(vec![printer(PrinterStatus::Printing)]);
    let state = AppState::new(db.clone(), Arc::new(Embedded)).with_tower(rx);
    Pop {
        app: router(state.clone()),
        lines: state.lines.clone(),
        _dir: dir,
        db,
        tower,
        grace,
        alan,
    }
}

impl Pop {
    async fn line(&self, method: Method, who: &(i64, String)) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri("/api/printers/voron/line")
            .header(header::COOKIE, &who.1)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(
            "203.0.113.9:5000".parse::<SocketAddr>().unwrap(),
        ));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn shown(&self) -> Value {
        serde_json::to_value(self.lines.shown().await.unwrap().remove("voron")).unwrap()
    }

    fn printers(&self) -> Vec<TowerPrinter> {
        self.tower.borrow().clone()
    }
}

#[tokio::test]
async fn the_first_in_line_has_their_turn_when_the_printer_frees_up() {
    let pop = pop().await;
    // From a phone too: a place in line is a member's own.
    assert_eq!(pop.line(Method::POST, &pop.grace).await.1["place"], 1);
    assert_eq!(pop.line(Method::POST, &pop.alan).await.1["place"], 2);
    assert_eq!(
        pop.line(Method::POST, &pop.grace).await.1["place"],
        1,
        "joined once"
    );
    assert_eq!(
        pop.shown().await,
        serde_json::json!({"waiting": 2, "turn": null})
    );

    // Busy, no one's turn.
    assert!(
        pop.lines
            .advance(&pop.printers(), 1000, 300)
            .await
            .unwrap()
            .is_empty()
    );
    // Free: Grace's, and only hers, held for five minutes.
    pop.tower.send_replace(vec![printer(PrinterStatus::Idle)]);
    assert_eq!(
        pop.lines.advance(&pop.printers(), 1000, 300).await.unwrap(),
        [(
            "voron".to_owned(),
            Given {
                user_id: pop.grace.0,
                name: "Grace Hopper".to_owned(),
                until: 1300
            }
        )]
    );
    assert!(
        pop.lines
            .advance(&pop.printers(), 1001, 300)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        pop.shown().await,
        serde_json::json!({"waiting": 1, "turn": {"owner": "Grace Hopper", "until": 1300}})
    );
    assert_eq!(
        pop.lines
            .holder("voron", 1300)
            .await
            .unwrap()
            .unwrap()
            .user_id,
        pop.grace.0
    );

    // She leaves: Alan's turn next.
    let (code, _) = pop.line(Method::DELETE, &pop.grace).await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    let (code, body) = pop.line(Method::DELETE, &pop.grace).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(
        pop.lines.advance(&pop.printers(), 1010, 300).await.unwrap(),
        [(
            "voron".to_owned(),
            Given {
                user_id: pop.alan.0,
                name: "Alan Turing".to_owned(),
                until: 1310
            }
        )]
    );
    // His runs out: no one's turn, and the line is empty.
    assert!(pop.lines.holder("voron", 1310).await.unwrap().is_some());
    // Past it, it holds the printer for no one, swept or not.
    assert_eq!(pop.lines.holder("voron", 1311).await.unwrap(), None);
    assert!(
        pop.lines
            .advance(&pop.printers(), 1311, 300)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(pop.lines.holder("voron", 1311).await.unwrap(), None);
    assert_eq!(pop.shown().await, Value::Null);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM printer_lines")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_free_printer_with_no_line_is_sent_to_not_waited_for() {
    let pop = pop().await;
    pop.tower.send_replace(vec![printer(PrinterStatus::Idle)]);
    let (code, body) = pop.line(Method::POST, &pop.grace).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "The Voron 2.4 is free: send your print to it now."
    );
    // A bed with a print on it is not free (#36): its line can be joined.
    let mut on_bed = printer(PrinterStatus::Idle);
    on_bed.on_bed = Some(pop_server::api::OnBed {
        job: None,
        since: 1,
    });
    pop.tower.send_replace(vec![on_bed]);
    assert_eq!(pop.line(Method::POST, &pop.grace).await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_group_is_told_whose_turn_it_is() {
    let pop = pop().await;
    let secrets = Secrets::new(KEY);
    let (discord, url) = Discord::start().await;
    secrets.set_setting(&pop.db, WEBHOOK, &url).await.unwrap();
    let (notifier, _) = notify::spawn(
        pop.db.clone(),
        secrets,
        reqwest::Client::new(),
        notify::Options::default(),
    );
    let _ticker = spawn(
        pop.lines.clone(),
        pop.tower.subscribe(),
        notifier,
        pop_server::config::Kiosk::default(),
        // And Grace, alone (#70): kept for the relay, which isn't asked here.
        Some(pop_server::messages::Messages::new(
            pop.db.clone(),
            pop_server::sign_in::SignIns::new(vec![], ""),
            "css",
            "",
        )),
    );
    pop.line(Method::POST, &pop.grace).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(discord.texts().is_empty(), "busy: no one's turn");
    pop.tower.send_replace(vec![printer(PrinterStatus::Idle)]);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while discord.texts().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the group was never told"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        discord.texts(),
        ["Grace, it's your turn on the Voron 2.4: it's held for you for 5 minutes."]
    );
    let kept: Vec<(i64, String, String, Option<String>, String, String)> =
        sqlx::query_as("SELECT user_id, kind, title, body, urgency, dedupe_key FROM messages")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert_eq!(kept.len(), 1, "one message, to Grace alone: {kept:?}");
    let (user, kind, title, body, urgency, key) = &kept[0];
    assert_eq!(
        (
            *user,
            kind.as_str(),
            title.as_str(),
            body.as_deref(),
            urgency.as_str()
        ),
        (
            pop.grace.0,
            "queue.your_turn",
            "It's your turn on the Voron 2.4",
            Some("It's held for you for 5 minutes."),
            "high"
        )
    );
    assert!(
        key.starts_with(&format!("turn:voron:{}:", pop.grace.0)),
        "{key}"
    );
}
