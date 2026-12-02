//! Which printers on the tower a print was sliced for (#24), and the aliases
//! admins add where slicers name a printer otherwise than BAM! does.
//!
//! The prints are the slicers' own files (crates/pop-gcode/tests/fixtures),
//! stored as an upload stores them; the printers are BAM! assets in the view
//! the tower follows. How two models compare is tested in src/models.rs.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_integrations::{bam::Asset, sync::View};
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

fn asset(id: &str, name: &str, model: Option<&str>) -> Asset {
    let mut fields = json!({"connection": "moonraker", "address": "http://10.0.0.9"});
    if let Some(m) = model {
        fields["model"] = json!(m);
    }
    serde_json::from_value(json!({
        "asset": {"id": id, "name": name, "updated_at": "2026-11-01T00:00:00Z"},
        "categories": [{"id": "printers", "name": "Printers"}],
        "field_values": fields,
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
        printers: vec![
            asset("birch", "Birch", Some("Ender-3 V2")),
            asset("alder", "Alder", Some("Ender-3")),
            asset("cedar", "Cedar", Some("Prusa MK4")),
            // In BAM!, not on the tower.
            asset("oak", "Oak", Some("MK4S")),
            asset("elm", "Elm", None),
            // Birch's model, spelled as SuperSlicer spells it.
            asset("fir", "Fir", Some("ENDER3V2")),
        ],
        ..View::default()
    };
    for (id, state) in [
        ("birch", "added"),
        ("alder", "added"),
        ("cedar", "added"),
        ("oak", "declined"),
        ("elm", "added"),
        ("fir", "added"),
    ] {
        sqlx::query(
            "INSERT INTO tower_printers (bam_id, state, name, decided_at) VALUES (?, ?, ?, 0)",
        )
        .bind(id)
        .bind(state)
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
        app: router(state),
        dir,
        db,
        grace,
        alan,
        ada,
        _view: tx,
    }
}

struct Res {
    code: StatusCode,
    body: Value,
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

    async fn send(&self, method: Method, uri: &str, who: &Account, body: Option<Value>) -> Res {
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
        Res {
            code,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// Each printer, as (name, fits, the first plate's fit).
    async fn printers(&self, id: &str, who: &Account) -> Vec<(String, bool, String)> {
        let r = self
            .send(
                Method::GET,
                &format!("/api/prints/{id}/printers"),
                who,
                None,
            )
            .await;
        assert_eq!(r.code, StatusCode::OK, "{}", r.body);
        r.body
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["name"].as_str().unwrap().to_owned(),
                    p["fits"].as_bool().unwrap(),
                    p["plates"][0]["fit"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    async fn audit(&self, kind: &str) -> Vec<String> {
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = ? ORDER BY id")
            .bind(kind)
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

fn row(name: &str, fits: bool, fit: &str) -> (String, bool, String) {
    (name.into(), fits, fit.into())
}

#[tokio::test]
async fn a_print_is_matched_to_the_printers_on_the_tower_it_was_sliced_for() {
    let pop = pop().await;
    // SuperSlicer writes "ENDER3V2"; BAM! says "Ender-3 V2".
    let id = pop
        .store(&pop.grace, "bracket.gcode", "superslicer-ender3v2.gcode")
        .await;
    assert_eq!(
        pop.printers(&id, &pop.grace).await,
        [
            row("Birch", true, "same"),
            row("Fir", true, "same"),
            row("Alder", false, "other"),
            row("Cedar", false, "other"),
            row("Elm", false, "printer_says_none"),
        ],
        "Oak is in BAM! but not on the tower"
    );
    // An admin sees it as its owner does; another member does not see it.
    assert_eq!(pop.printers(&id, &pop.ada).await.len(), 5);
    let r = pop
        .send(
            Method::GET,
            &format!("/api/prints/{id}/printers"),
            &pop.alan,
            None,
        )
        .await;
    assert_eq!(r.code, StatusCode::NOT_FOUND, "{}", r.body);
    // A file that says nothing of its printer fits none.
    let none = pop
        .store(&pop.grace, "none.gcode", "prusaslicer-no-presets.gcode")
        .await;
    let got = pop.printers(&none, &pop.grace).await;
    assert!(
        got.iter()
            .all(|(_, fits, fit)| !fits && fit == "file_says_none"),
        "{got:?}"
    );
}

#[tokio::test]
async fn an_admins_alias_joins_a_model_until_it_is_taken_away() {
    let pop = pop().await;
    // PrusaSlicer writes "MK4S"; the space's Cedar is an MK4 (say, upgraded
    // in all but name).
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    assert_eq!(
        pop.printers(&id, &pop.grace).await[..3],
        [
            row("Alder", false, "other"),
            row("Birch", false, "other"),
            row("Cedar", false, "other"),
        ]
    );
    let models = pop
        .send(Method::GET, "/api/admin/models", &pop.ada, None)
        .await;
    assert_eq!(models.code, StatusCode::OK, "{}", models.body);
    assert_eq!(
        models.body,
        json!({
            "aliases": [],
            // Birch's and Fir's model, once.
            "printers": ["Ender-3", "Ender-3 V2", "Prusa MK4"],
            "unmatched": [{"file_model": "MK4S", "prints": 1}],
        })
    );

    let made = pop
        .send(
            Method::POST,
            "/api/admin/model-aliases",
            &pop.ada,
            Some(json!({"file_model": " MK4S ", "printer_model": "Prusa MK4"})),
        )
        .await;
    assert_eq!(made.code, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["file_model"], "MK4S");
    assert_eq!(
        pop.printers(&id, &pop.grace).await[0],
        row("Cedar", true, "alias")
    );
    let models = pop
        .send(Method::GET, "/api/admin/models", &pop.ada, None)
        .await;
    assert_eq!(models.body["unmatched"], json!([]));
    assert_eq!(models.body["aliases"][0]["printer_model"], "Prusa MK4");
    assert_eq!(
        pop.audit("model_alias_added").await,
        ["ada said a file sliced for \"MK4S\" runs on the \"Prusa MK4\""]
    );

    // The same alias spelled otherwise, one model with itself, and nothing.
    for (body, code, says) in [
        (
            json!({"file_model": "mk-4s", "printer_model": "Original Prusa MK4"}),
            StatusCode::CONFLICT,
            "POP has that alias already, perhaps spelled another way",
        ),
        (
            json!({"file_model": "ENDER3V2", "printer_model": "Ender-3 V2"}),
            StatusCode::BAD_REQUEST,
            "\"ENDER3V2\" and \"Ender-3 V2\" are one model already: POP matches them without an alias",
        ),
        (
            json!({"file_model": " - ", "printer_model": "Ender-3 V2"}),
            StatusCode::BAD_REQUEST,
            "file_model: a printer model, with a letter or digit in it, at most 128 characters",
        ),
        (
            json!({"file_model": "MK4S", "printer_model": "x".repeat(129)}),
            StatusCode::BAD_REQUEST,
            "printer_model: a printer model, with a letter or digit in it, at most 128 characters",
        ),
    ] {
        let r = pop
            .send(
                Method::POST,
                "/api/admin/model-aliases",
                &pop.ada,
                Some(body.clone()),
            )
            .await;
        assert_eq!(r.code, code, "{body}: {}", r.body);
        assert_eq!(r.body["error"], says, "{body}");
    }
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM model_aliases")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(n, 1);

    let alias = made.body["id"].as_i64().unwrap();
    let gone = pop
        .send(
            Method::DELETE,
            &format!("/api/admin/model-aliases/{alias}"),
            &pop.ada,
            None,
        )
        .await;
    assert_eq!(gone.code, StatusCode::NO_CONTENT, "{}", gone.body);
    assert_eq!(
        pop.printers(&id, &pop.grace).await[2],
        row("Cedar", false, "other")
    );
    assert_eq!(
        pop.audit("model_alias_removed").await,
        ["ada took away the alias of \"MK4S\" for the \"Prusa MK4\""]
    );
    let again = pop
        .send(
            Method::DELETE,
            &format!("/api/admin/model-aliases/{alias}"),
            &pop.ada,
            None,
        )
        .await;
    assert_eq!(again.code, StatusCode::NOT_FOUND, "{}", again.body);
}
