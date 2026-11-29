//! Admin settings (#89): the kiosk's, set on the desk over the
//! configuration file's and back, and what each adapter is. That a setting
//! set here is in effect where it is used is tested beside each use
//! (tests/bed_cleared.rs).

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
    api::Role,
    assets::Embedded,
    audit::Actor,
    config::{BedClearedBy, Kiosk},
    db, router, settings,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    app: Router,
    ada: String,
    grace: String,
    file: Kiosk,
}

async fn pop() -> Pop {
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
    let ada = account(Role::Admin, "ada").await;
    let grace = account(Role::Member, "grace").await;
    let file = Kiosk {
        idle_secs: 120,
        ..Kiosk::default()
    };
    Pop {
        app: router(AppState::new(db.clone(), Arc::new(Embedded)).with_kiosk(file.clone())),
        _dir: dir,
        db,
        ada,
        grace,
        file,
    }
}

impl Pop {
    async fn send(
        &self,
        method: Method,
        uri: &str,
        who: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, who);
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
}

#[tokio::test]
async fn the_desk_sets_the_kiosks_settings_over_the_files_and_back() {
    let pop = pop().await;
    let (code, body) = pop
        .send(Method::GET, "/api/admin/settings", &pop.ada, None)
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        body["idle_secs"],
        json!({"value": "120", "on_desk": false}),
        "the file's"
    );
    assert_eq!(
        body["turn_hold_secs"],
        json!({"value": "300", "on_desk": false})
    );
    assert_eq!(
        body["bed_cleared_by"],
        json!({"value": "member", "on_desk": false})
    );
    assert_eq!(
        body["adapters"],
        json!({"bam": false, "go2rtc": false, "sign_in": [], "cards": false,
               "training": "local", "group_chat": false, "feedback": false,
               "messages": null})
    );

    for (key, value) in [
        ("kiosk.idle_secs", "45"),
        ("kiosk.turn_hold_secs", " 600 "),
        ("kiosk.bed_cleared_by", "admin"),
    ] {
        let (code, body) = pop
            .send(
                Method::PUT,
                &format!("/api/admin/settings/{key}"),
                &pop.ada,
                Some(json!({"value": value})),
            )
            .await;
        assert_eq!(code, StatusCode::NO_CONTENT, "{key}: {body}");
    }
    let k = settings::kiosk(&pop.db, &pop.file).await;
    assert_eq!(
        (k.idle_secs, k.turn_hold_secs, k.bed_cleared_by),
        (45, 600, BedClearedBy::Admin)
    );
    let (_, body) = pop
        .send(Method::GET, "/api/admin/settings", &pop.ada, None)
        .await;
    assert_eq!(
        body["turn_hold_secs"],
        json!({"value": "600", "on_desk": true})
    );

    // Back to the file's.
    let (code, _) = pop
        .send(
            Method::PUT,
            "/api/admin/settings/kiosk.idle_secs",
            &pop.ada,
            Some(json!({"value": null})),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    assert_eq!(settings::kiosk(&pop.db, &pop.file).await.idle_secs, 120);

    for (key, value, code, says) in [
        (
            "kiosk.idle_secs",
            json!("10"),
            StatusCode::BAD_REQUEST,
            "How long a kiosk session lasts left alone: a number of seconds, 15 to 3600",
        ),
        (
            "kiosk.turn_hold_secs",
            json!("a while"),
            StatusCode::BAD_REQUEST,
            "How long a printer is held for its line: a number of seconds, 60 to 3600",
        ),
        (
            "kiosk.bed_cleared_by",
            json!("anyone"),
            StatusCode::BAD_REQUEST,
            "Who may say a bed is cleared: member or admin",
        ),
        (
            "prints.keep_days",
            json!("3"),
            StatusCode::NOT_FOUND,
            "there is no setting \"prints.keep_days\": the settings are kiosk.idle_secs, kiosk.turn_hold_secs, kiosk.bed_cleared_by",
        ),
    ] {
        let (got, body) = pop
            .send(
                Method::PUT,
                &format!("/api/admin/settings/{key}"),
                &pop.ada,
                Some(json!({"value": value})),
            )
            .await;
        assert_eq!((got, body["error"].as_str()), (code, Some(says)), "{key}");
    }
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'setting_changed' ORDER BY id")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert_eq!(
        audit,
        [
            "ada set kiosk.idle_secs to 45",
            "ada set kiosk.turn_hold_secs to 600",
            "ada set kiosk.bed_cleared_by to admin",
            "ada set kiosk.idle_secs back to the configuration file's",
        ]
    );
    // Only an admin's.
    let (code, _) = pop
        .send(Method::GET, "/api/admin/settings", &pop.grace, None)
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
}
