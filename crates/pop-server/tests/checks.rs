//! The check engine (#43): how admins set each check, tower-wide and for a
//! printer, and that a member carrying on past a warning is audited. What
//! the engine does with each mode is tested in src/checks.rs; what each
//! check asks, in #44's tests.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_server::{
    AppState,
    api::{CheckKind, CheckMode, Role, User},
    assets::Embedded,
    audit::Actor,
    checks::{self, CarryOnError, Modes, Outcome},
    db, router,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    app: Router,
    ada: (User, String),
    grace: User,
}

async fn account(db: &SqlitePool, role: Role, username: &'static str) -> (User, String) {
    let u = users::create(
        db,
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
    let t = users::start_session(db, &u, false).await.unwrap();
    (
        User {
            id: u.id,
            username: username.into(),
            name: username.into(),
            role,
        },
        format!("pop_session={t}"),
    )
}

async fn pop() -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let ada = account(&db, Role::Admin, "ada").await;
    let grace = account(&db, Role::Member, "grace").await.0;
    Pop {
        app: router(AppState::new(db.clone(), Arc::new(Embedded))),
        _dir: dir,
        db,
        ada,
        grace,
    }
}

impl Pop {
    async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, &self.ada.1);
        let mut req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        req.extensions_mut().insert(ConnectInfo(
            "203.0.113.9:5000".parse::<SocketAddr>().unwrap(),
        ));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn audit(&self, kind: &str) -> Vec<String> {
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = ? ORDER BY id")
            .bind(kind)
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn an_admin_sets_each_check_tower_wide_and_for_a_printer() {
    let pop = pop().await;
    let (code, body) = pop.send(Method::GET, "/api/admin/checks", None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "tower": [
                {"check": "training", "mode": "block"},
                {"check": "bed_cleared", "mode": "block"},
                {"check": "model", "mode": "warn"},
                {"check": "material", "mode": "warn"},
                {"check": "filament", "mode": "warn"},
            ],
            "overrides": [],
        })
    );

    for (uri, mode) in [
        ("/api/admin/checks/model", json!("block")),
        ("/api/admin/printers/voron/checks/material", json!("off")),
        ("/api/admin/printers/voron/checks/model", json!("warn")),
        ("/api/admin/printers/mk4/checks/bed_cleared", json!("warn")),
    ] {
        let (code, body) = pop
            .send(Method::PUT, uri, Some(json!({"mode": mode})))
            .await;
        assert_eq!(code, StatusCode::NO_CONTENT, "{uri}: {body}");
    }
    let (_, body) = pop.send(Method::GET, "/api/admin/checks", None).await;
    assert_eq!(body["tower"][2], json!({"check": "model", "mode": "block"}));
    assert_eq!(
        body["overrides"],
        json!([
            {"printer": "mk4", "check": "bed_cleared", "mode": "warn"},
            {"printer": "voron", "check": "model", "mode": "warn"},
            {"printer": "voron", "check": "material", "mode": "off"},
        ])
    );
    // What the engine reads is what was set.
    let m = Modes::load(&pop.db).await.unwrap();
    assert_eq!(m.mode("voron", CheckKind::Model), CheckMode::Warn);
    assert_eq!(m.mode("ender", CheckKind::Model), CheckMode::Block);
    assert_eq!(m.mode("voron", CheckKind::Material), CheckMode::Off);

    // A printer's own setting taken away: the tower's again.
    let (code, _) = pop
        .send(
            Method::PUT,
            "/api/admin/printers/voron/checks/model",
            Some(json!({"mode": null})),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    let m = Modes::load(&pop.db).await.unwrap();
    assert_eq!(m.mode("voron", CheckKind::Model), CheckMode::Block);

    for (uri, body, code, says) in [
        (
            "/api/admin/checks/model",
            json!({"mode": null}),
            StatusCode::BAD_REQUEST,
            Some("mode: off, warn or block. A check is always set tower-wide"),
        ),
        (
            "/api/admin/checks/nozzle",
            json!({"mode": "warn"}),
            StatusCode::NOT_FOUND,
            Some(
                "there is no check \"nozzle\": the checks are training, bed_cleared, model, material, filament",
            ),
        ),
        (
            "/api/admin/checks/model",
            json!({"mode": "loud"}),
            StatusCode::BAD_REQUEST,
            None,
        ),
    ] {
        let (got, said) = pop.send(Method::PUT, uri, Some(body.clone())).await;
        assert_eq!(got, code, "{uri} {body}: {said}");
        if let Some(says) = says {
            assert_eq!(said["error"], says);
        }
    }
    assert_eq!(
        pop.audit("check_mode_set").await,
        [
            "ada set the printer model check to block for the tower",
            "ada set the material check to off for the printer voron",
            "ada set the printer model check to warn for the printer voron",
            "ada set the bed check to warn for the printer mk4",
            "ada set the printer model check for the printer voron back to the tower's",
        ]
    );
}

#[tokio::test]
async fn carrying_on_past_a_warning_is_audited_and_a_block_is_never_carried_past() {
    let pop = pop().await;
    let modes = Modes::default();
    let fail = |which: CheckKind| {
        move |k: CheckKind| async move {
            if k == which {
                Outcome::Fail("it was sliced for an MK4S".into())
            } else {
                Outcome::Pass("fine".into())
            }
        }
    };
    // The model warns by default; training blocks.
    let warned = checks::run(&modes, "voron", fail(CheckKind::Model)).await;
    let blocked = checks::run(&modes, "voron", fail(CheckKind::Training)).await;
    let passed = checks::run(&modes, "voron", fail(CheckKind::Material)).await;
    assert!(warned.warned && !warned.blocked);
    assert!(blocked.blocked);

    let mut tx = pop.db.begin().await.unwrap();
    checks::carried_on(&mut tx, &pop.grace, "Voron 2.4", "bracket.gcode", &warned)
        .await
        .unwrap();
    assert!(matches!(
        checks::carried_on(&mut tx, &pop.grace, "Voron 2.4", "bracket.gcode", &blocked).await,
        Err(CarryOnError::Blocked)
    ));
    tx.commit().await.unwrap();
    // The material warns too, so "passed" warned: set it off and nothing
    // warns, and nothing is recorded.
    assert!(passed.warned);
    let (code, _) = pop
        .send(
            Method::PUT,
            "/api/admin/checks/material",
            Some(json!({"mode": "off"})),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    let quiet = checks::run(
        &Modes::load(&pop.db).await.unwrap(),
        "voron",
        fail(CheckKind::Material),
    )
    .await;
    assert!(!quiet.warned && !quiet.blocked);
    let mut tx = pop.db.begin().await.unwrap();
    checks::carried_on(&mut tx, &pop.grace, "Voron 2.4", "bracket.gcode", &quiet)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        pop.audit("checks_overridden").await,
        [
            "grace sent \"bracket.gcode\" to Voron 2.4 past a warning: Printer model: it was sliced for an MK4S"
        ]
    );
    let subject: Option<String> =
        sqlx::query_scalar("SELECT subject_name FROM audit WHERE kind = 'checks_overridden'")
            .fetch_one(&pop.db)
            .await
            .unwrap();
    assert_eq!(subject.as_deref(), Some("grace"));
}
