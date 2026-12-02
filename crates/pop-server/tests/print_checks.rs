//! The checks (#44): training, the bed, the printer model and the material,
//! each asked of a real slicer's file and printers in BAM!'s view, and each
//! in every mode (#43's off, warn and block). Enough filament on the shelf
//! is #78's, in Phase 3.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_integrations::{bam::Asset, sync::View};
use pop_printers::{Job, PrinterState, PrinterStatus};
use pop_server::{
    AppState,
    api::{Role, User},
    assets::Embedded,
    audit::Actor,
    backup, config, db, prints, router,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../pop-gcode/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn asset(id: &str, name: &str, fields: Value) -> Asset {
    let mut f = json!({"connection": "moonraker", "address": "http://10.0.0.9"});
    for (k, v) in fields.as_object().unwrap() {
        f[k] = v.clone();
    }
    serde_json::from_value(json!({
        "asset": {"id": id, "name": name, "updated_at": "2026-11-01T00:00:00Z"},
        "categories": [{"id": "printers", "name": "Printers"}],
        "field_values": f,
    }))
    .unwrap()
}

struct Account {
    user: User,
    cookie: String,
}

struct Pop {
    dir: tempfile::TempDir,
    db: SqlitePool,
    state: AppState,
    app: Router,
    grace: Account,
    alan: Account,
    ada: Account,
    _view: tokio::sync::watch::Sender<View>,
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
            Account {
                user: User {
                    id: u.id,
                    username: username.into(),
                    name: username.into(),
                    role,
                },
                cookie: format!("pop_session={t}"),
            }
        }
    };
    let grace = account(Role::Member, "grace").await;
    let alan = account(Role::Member, "alan").await;
    let ada = account(Role::Admin, "ada").await;
    let view = View {
        assets: vec![
            // The print's own printer, needing Prusa training.
            asset(
                "mk4s",
                "Lefty",
                json!({"model": "Prusa MK4S", "materials": "pla, PETG", "training": "Prusa"}),
            ),
            // Another model.
            asset("mk4", "Righty", json!({"model": "MK4", "materials": "PLA"})),
            // The same model, another filament.
            asset(
                "petg",
                "Petra",
                json!({"model": "MK4S", "materials": "PETG"}),
            ),
            // Nothing said of it.
            asset("bare", "Bare", json!({})),
            // In BAM!, not on the tower.
            asset("oak", "Oak", json!({"model": "MK4S", "materials": "PLA"})),
        ],
        ..View::default()
    };
    for id in ["mk4s", "mk4", "petg", "bare"] {
        sqlx::query(
            "INSERT INTO tower_printers (bam_id, state, name, decided_at) VALUES (?, 'added', ?, 0)",
        )
        .bind(id)
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    }
    let (tx, rx) = tokio::sync::watch::channel(view);
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_files_dir(dir.path().join(backup::FILES_DIR))
        .with_prints(config::Prints::default())
        .with_bam_sync(rx);
    Pop {
        app: router(state.clone()),
        state,
        dir,
        db,
        grace,
        alan,
        ada,
        _view: tx,
    }
}

impl Pop {
    async fn store(&self, who: &Account, name: &str, fixture_name: &str) -> String {
        let up = self.dir.path().join("uploads");
        std::fs::create_dir_all(&up).unwrap();
        let file = up.join(format!("{name}.part"));
        std::fs::write(&file, fixture(fixture_name)).unwrap();
        prints::store(
            &self.db,
            &self.dir.path().join(backup::FILES_DIR),
            &config::Prints::default(),
            &who.user,
            name,
            &file,
        )
        .await
        .unwrap()
        .id
    }

    async fn train(&self, who: &Account, level: &str) {
        sqlx::query("INSERT INTO user_training (user_id, training) VALUES (?, ?)")
            .bind(who.user.id)
            .bind(level)
            .execute(&self.db)
            .await
            .unwrap();
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        who: &Account,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, &who.cookie);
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

    async fn checks(&self, print: &str, printer: &str) -> Value {
        let (code, body) = self
            .send(
                Method::GET,
                &format!("/api/prints/{print}/printers/{printer}/checks"),
                &self.grace,
                None,
            )
            .await;
        assert_eq!(code, StatusCode::OK, "{body}");
        body
    }

    async fn set(&self, check: &str, mode: &str) {
        let (code, body) = self
            .send(
                Method::PUT,
                &format!("/api/admin/checks/{check}"),
                &self.ada,
                Some(json!({"mode": mode})),
            )
            .await;
        assert_eq!(code, StatusCode::NO_CONTENT, "{body}");
    }
}

/// Each result as (check, passed, reason).
fn results(v: &Value) -> Vec<(String, bool, String)> {
    v["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["check"].as_str().unwrap().to_owned(),
                r["passed"].as_bool().unwrap(),
                r["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn r(check: &str, passed: bool, reason: &str) -> (String, bool, String) {
    (check.into(), passed, reason.into())
}

#[tokio::test]
async fn each_check_says_why_it_passes() {
    let pop = pop().await;
    pop.train(&pop.grace, "prusa").await;
    let print = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let v = pop.checks(&print, "mk4s").await;
    assert_eq!(
        results(&v),
        [
            r(
                "training",
                true,
                "Training: you're trained on this printer."
            ),
            r("bed_cleared", true, "Bed: the bed is clear."),
            r(
                "model",
                true,
                "Printer model: it was sliced for this printer, the Prusa MK4S."
            ),
            r("material", true, "Material: this printer takes PLA."),
            r(
                "filament",
                true,
                "Filament: POP doesn't read the filament from BAM!."
            ),
        ]
    );
    assert_eq!(
        (v["blocked"].clone(), v["warned"].clone()),
        (json!(false), json!(false))
    );
    // A printer that says nothing of itself, and a file that says nothing of
    // its printer, pass, saying so: no check can tell.
    let bare = pop.checks(&print, "bare").await;
    assert_eq!(
        results(&bare)[2..],
        [
            r(
                "model",
                true,
                "Printer model: BAM! doesn't say what model this printer is."
            ),
            r(
                "material",
                true,
                "Material: BAM! doesn't say what this printer takes."
            ),
            r(
                "filament",
                true,
                "Filament: POP doesn't read the filament from BAM!."
            ),
        ]
    );
    assert_eq!(
        results(&bare)[0],
        r(
            "training",
            true,
            "Training: this printer needs no training."
        )
    );
    let unsaid = pop
        .store(&pop.grace, "none.gcode", "prusaslicer-no-presets.gcode")
        .await;
    assert_eq!(
        results(&pop.checks(&unsaid, "mk4").await)[2],
        r(
            "model",
            true,
            "Printer model: the file doesn't say what printer it was sliced for."
        )
    );
}

/// A print and printer for which `check` alone fails, and what it says.
async fn failing(pop: &Pop, check: &str) -> (String, &'static str, &'static str) {
    let print = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    match check {
        // Grace has no Prusa training.
        "training" => (
            print,
            "mk4s",
            "Training: This printer needs Prusa training. Ask an admin once you have it.",
        ),
        "bed_cleared" => {
            pop.train(&pop.grace, "prusa").await;
            let done = PrinterState {
                status: PrinterStatus::Done,
                job: Some(Job {
                    name: "gear_housing.gcode".into(),
                    owner: Some("Sam Lee".into()),
                }),
                ..PrinterState::offline()
            };
            pop.state.beds.observe("mk4s", &done).await.unwrap();
            (
                print,
                "mk4s",
                "Bed: Sam's gear_housing is still on the bed. Take it off and say the bed is cleared first.",
            )
        }
        "model" => (
            print,
            "mk4",
            "Printer model: it was sliced for the MK4S, and this printer is the MK4. Slice it again for this one.",
        ),
        "material" => (
            print,
            "petg",
            "Material: the print uses PLA, and this printer takes PETG.",
        ),
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn each_check_in_each_mode() {
    for check in ["training", "bed_cleared", "model", "material"] {
        for mode in ["off", "warn", "block"] {
            let pop = pop().await;
            let (print, printer, says) = failing(&pop, check).await;
            pop.set(check, mode).await;
            let v = pop.checks(&print, printer).await;
            let got = results(&v);
            let mine: Vec<_> = got.iter().filter(|(c, ..)| c == check).collect();
            // The precondition: every other check passes, so what is blocked
            // or warned of is this one's.
            assert!(
                got.iter()
                    .filter(|(c, ..)| c != check)
                    .all(|(_, passed, _)| *passed),
                "{check} {mode}: {got:?}"
            );
            match mode {
                "off" => assert!(mine.is_empty(), "{check} off: {got:?}"),
                _ => assert_eq!(mine, [&r(check, false, says)], "{check} {mode}"),
            }
            assert_eq!(v["blocked"], json!(mode == "block"), "{check} {mode}: {v}");
            assert_eq!(v["warned"], json!(mode == "warn"), "{check} {mode}: {v}");
            assert!(
                v["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["mode"] != "off"),
                "{v}"
            );
        }
    }
}

#[tokio::test]
async fn only_a_waiting_print_of_your_own_is_checked_for_a_printer_on_the_tower() {
    let pop = pop().await;
    let print = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    for (uri, who) in [
        (
            format!("/api/prints/{print}/printers/mk4s/checks"),
            &pop.alan,
        ),
        (
            format!("/api/prints/{print}/printers/oak/checks"),
            &pop.grace,
        ),
        (
            format!("/api/prints/{print}/printers/nowhere/checks"),
            &pop.grace,
        ),
        (
            format!("/api/prints/{print}/printers/mk4s/checks?plate=2"),
            &pop.grace,
        ),
        (
            "/api/prints/nothing/printers/mk4s/checks".to_owned(),
            &pop.grace,
        ),
    ] {
        let (code, body) = pop.send(Method::GET, &uri, who, None).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{uri}: {body}");
    }
    // An expired print is not sent anywhere.
    sqlx::query("UPDATE prints SET expired_at = 1 WHERE id = ?")
        .bind(&print)
        .execute(&pop.db)
        .await
        .unwrap();
    let (code, _) = pop
        .send(
            Method::GET,
            &format!("/api/prints/{print}/printers/mk4s/checks"),
            &pop.grace,
            None,
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
}
