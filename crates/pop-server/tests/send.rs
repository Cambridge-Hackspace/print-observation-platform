//! Sending a print to a printer (#45): at the kiosk, the checks, the file to
//! the printer and started, and who sent what, where and when, against a
//! fake BAM! and a fake Moonraker run by POP's own runner. Nothing is left
//! half-done: a print not sent is still waiting, and the printer has no file
//! POP did not start.

use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use ::tower::ServiceExt as _;
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_gcode::drawing::{Drawing, Limits};
use pop_integrations::{
    bam::Bam,
    fakes::bam::{FakeBam, TOKEN},
    printers::FieldMap,
    sync,
};
use pop_printers::{
    Job, PrinterState, PrinterStatus, fakes::moonraker::FakeMoonraker, fleet::Backoff,
};
use pop_server::{
    AppState,
    api::{Role, TowerPrinter, TowerState, User},
    assets::Embedded,
    audit::Actor,
    backup, config, db,
    pins::DbPins,
    prints, router, run,
    secrets::Secrets,
    tower,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::watch;

const RECORDING: &str =
    include_str!("../../pop-integrations/tests/recordings/v0.20.0/recordings.json");
const FILAMENT: &str =
    include_str!("../../pop-integrations/tests/recordings/v0.20.1/filament.json");
/// Inside the space: a configured network with a kiosk checked in from it.
const LOCAL: &str = "192.168.1.40:5000";
const REMOTE: &str = "203.0.113.9:5000";

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../pop-gcode/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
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
    fake: FakeBam,
    printer: FakeMoonraker,
    tower: watch::Receiver<Vec<TowerPrinter>>,
    voron: String,
    grace: Account,
    alan: Account,
    ada: Account,
}

/// POP with the Voron on the tower, pointed at a fake Moonraker; its model
/// and training as `model` and `training` say (BAM!'s recording has
/// "Voron 2.4 R2" and "advanced").
async fn pop(model: &str, training: &str) -> Pop {
    pop_with(model, training, false).await
}

/// The same, reading the filament from BAM! too (#78) when `filament`: the
/// recorded BAM! v0.20.1's, served by the same fake, its ids as
/// `filament.<name>`.
async fn pop_with(model: &str, training: &str, filament: bool) -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let fake = FakeBam::start_all(&[("", RECORDING), ("filament.", FILAMENT)]).await;
    let printer = FakeMoonraker::start().await;
    let voron = fake.id("voron").to_owned();
    fake.edit_without_event(&voron, "address", &printer.url());
    fake.edit_without_event(&voron, "model", model);
    fake.edit_without_event(&voron, "training", training);
    tower::decide(
        &db,
        &voron,
        "Voron 2.4",
        TowerState::Added,
        &Actor::command_line(),
        "a test".into(),
    )
    .await
    .unwrap();
    let (view, _) = sync::spawn(
        Bam::new(fake.url(), TOKEN).unwrap(),
        fake.id("printers").to_owned(),
        sync::Options {
            first_retry: Duration::from_millis(50),
            ..sync::Options::default()
        },
    );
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
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_files_dir(dir.path().join(backup::FILES_DIR))
        .with_prints(config::Prints::default())
        .with_bam_sync(view.clone());
    let state = if filament {
        let (spools, _) = sync::spawn_watch(
            Bam::new(fake.url(), TOKEN).unwrap(),
            sync::Watch::filament(fake.id("filament.filament")),
            sync::Options {
                first_retry: Duration::from_millis(50),
                ..sync::Options::default()
            },
        );
        let source = pop_server::filament::FilamentSource {
            view: spools.clone(),
            fields: config::FilamentFields::default(),
            client: Some(Bam::new(fake.url(), TOKEN).unwrap()),
            category: fake.id("filament.filament").to_owned(),
            adding: false,
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while spools.borrow().reads == 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the filament never read"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        state.with_filament(source)
    } else {
        state
    };
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        Instant::now() - Duration::from_secs(5),
    );
    let (tower_rx, _) = run::spawn(run::Runner {
        db: db.clone(),
        beds: state.beds.clone(),
        senders: state.senders.clone(),
        sent: state.sent.clone(),
        lines: state.lines.clone(),
        files_dir: state.files_dir.clone(),
        secrets: Secrets::none(),
        fields: FieldMap::default(),
        view,
        events: state.events.clone(),
        decided: state.decided.clone(),
        pins: Arc::new(DbPins::load(db.clone()).await.unwrap()),
        backoff: Backoff {
            first: Duration::from_millis(50),
            max: Duration::from_millis(200),
            healthy_after: Duration::from_secs(60),
        },
        cameras: None,
    });
    let state = state.with_tower(tower_rx.clone());
    let pop = Pop {
        app: router(state.clone()),
        state,
        dir,
        db,
        fake,
        printer,
        tower: tower_rx,
        voron,
        grace,
        alan,
        ada,
    };
    pop.until("the Voron idle", |v| v.state.status == PrinterStatus::Idle)
        .await;
    pop
}

impl Pop {
    async fn until(&self, what: &str, ok: impl Fn(&TowerPrinter) -> bool) -> TowerPrinter {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(p) = self.tower.borrow().iter().find(|p| p.id == self.voron)
                && ok(p)
            {
                return p.clone();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "never {what}: {:#?}",
                *self.tower.borrow()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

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

    async fn request(
        &self,
        method: Method,
        uri: &str,
        who: &Account,
        from: &str,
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
        req.extensions_mut()
            .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Send `print` from the spool the filament recording names `spool`.
    async fn send_from(&self, print: &str, who: &Account, spool: &str) -> (StatusCode, Value) {
        let spool = self.fake.id(&format!("filament.{spool}")).to_owned();
        self.request(
            Method::POST,
            &format!("/api/prints/{print}/send"),
            who,
            LOCAL,
            Some(json!({"printer": self.voron, "carry_on": true, "spool": spool})),
        )
        .await
    }

    async fn send(&self, print: &str, who: &Account, carry_on: bool) -> (StatusCode, Value) {
        self.request(
            Method::POST,
            &format!("/api/prints/{print}/send"),
            who,
            LOCAL,
            Some(json!({"printer": self.voron, "carry_on": carry_on})),
        )
        .await
    }

    async fn waiting(&self, who: &Account) -> Vec<String> {
        let (_, body) = self
            .request(Method::GET, "/api/prints", who, LOCAL, None)
            .await;
        body.as_array()
            .unwrap()
            .iter()
            .map(|p| p["filename"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn sends(&self) -> Vec<(String, String, String, bool)> {
        sqlx::query_as(
            "SELECT owner_name, printer_name, sent_as, past_warnings FROM sends ORDER BY id",
        )
        .fetch_all(&self.db)
        .await
        .unwrap()
    }

    async fn audit(&self, kind: &str) -> Vec<String> {
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = ? ORDER BY id")
            .bind(kind)
            .fetch_all(&self.db)
            .await
            .unwrap()
    }

    fn uploads(&self) -> Vec<String> {
        self.printer
            .asked()
            .into_iter()
            .filter(|a| a.contains("upload"))
            .collect()
    }
}

#[tokio::test]
async fn a_member_at_the_kiosk_sends_a_print_and_it_runs_named_as_theirs() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    // Nothing reaches the printer before the print is sent.
    assert!(pop.uploads().is_empty());
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["sent_as"], "plate.gcode");
    assert_eq!(body["printer_name"], "Voron 2.4");
    assert_eq!(
        pop.printer.files()["plate.gcode"],
        fixture("prusaslicer-mk4s.gcode")
    );
    // Running, and the tower says whose: the printer itself cannot.
    let p = pop
        .until("printing grace's", |p| {
            p.state.status == PrinterStatus::Printing
                && p.state.job.as_ref().and_then(|j| j.owner.as_deref()) == Some("grace")
        })
        .await;
    assert_eq!(p.state.job.unwrap().name, "plate.gcode");
    // Off the waiting list, files and all; recorded and audited.
    assert!(pop.waiting(&pop.grace).await.is_empty());
    let kept = std::fs::read_dir(
        pop.dir
            .path()
            .join(backup::FILES_DIR)
            .join(prints::PRINTS_DIR),
    )
    .map(|d| d.count())
    .unwrap_or(0);
    assert_eq!(kept, 0, "the print's file is gone");
    assert_eq!(
        pop.sends().await,
        [(
            "grace".into(),
            "Voron 2.4".into(),
            "plate.gcode".into(),
            false
        )]
    );
    assert_eq!(
        pop.audit("print_sent").await,
        ["grace sent \"plate.gcode\" to the Voron 2.4"]
    );
    assert!(pop.audit("checks_overridden").await.is_empty());
    // And the bed has grace's print on it (#36).
    let p = pop.until("on the bed", |p| p.on_bed.is_some()).await;
    assert_eq!(
        p.on_bed.unwrap().job.unwrap().owner.as_deref(),
        Some("grace")
    );
    // A print started at the printer itself is nobody's POP knows.
    pop.printer
        .set(json!({"print_stats": {"state": "printing", "filename": "at_the_printer.gcode"}}));
    let p = pop
        .until("printing the other", |p| {
            p.state.job.as_ref().map(|j| j.name.as_str()) == Some("at_the_printer.gcode")
        })
        .await;
    assert_eq!(p.state.job.unwrap().owner, None);
}

#[tokio::test]
async fn a_warning_stops_it_until_the_member_carries_on_which_is_audited() {
    // BAM!'s Voron is a "Voron 2.4 R2"; the file was sliced for an MK4S.
    let pop = pop("Voron 2.4 R2", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["checks"]["warned"], true);
    assert_eq!(body["checks"]["blocked"], false);
    assert!(pop.uploads().is_empty(), "nothing sent before carrying on");
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);

    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(pop.sends().await[0].3, "sent past a warning");
    assert_eq!(
        pop.audit("checks_overridden").await,
        [
            "grace sent \"plate.gcode\" to Voron 2.4 past a warning: Printer model: it was sliced for the MK4S, and this printer is the Voron 2.4 R2. Slice it again for this one."
        ]
    );
}

#[tokio::test]
async fn a_block_stops_it_whatever_the_member_says() {
    let pop = pop("MK4S", "advanced").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    for carry_on in [false, true] {
        let (code, body) = pop.send(&id, &pop.grace, carry_on).await;
        assert_eq!(code, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["checks"]["blocked"], true);
        assert_eq!(
            body["error"],
            "Training: This printer needs advanced training. Ask an admin once you have it."
        );
    }
    assert!(pop.uploads().is_empty());
    assert!(pop.sends().await.is_empty());
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);
}

#[tokio::test]
async fn a_printer_that_refuses_leaves_the_print_waiting_and_nothing_on_the_printer() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    pop.printer.refuse_starts(Some("Klippy Disconnected"));
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "The printer wouldn't start it: Klippy Disconnected"
    );
    assert!(pop.printer.files().is_empty(), "taken back off the printer");
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);
    assert!(pop.sends().await.is_empty());
    assert!(pop.audit("print_sent").await.is_empty());
    // Let go, so it can be sent once the printer will take it.
    pop.printer.refuse_starts(None);
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn only_its_owner_at_the_kiosk_sends_it_to_a_free_printer_on_the_tower() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    // From outside the space: the kiosk's to do.
    let (code, _) = pop
        .request(
            Method::POST,
            &format!("/api/prints/{id}/send"),
            &pop.grace,
            REMOTE,
            Some(json!({"printer": pop.voron})),
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    // Someone else's, even to an admin, who sees it: it is theirs to send.
    let (code, _) = pop.send(&id, &pop.alan, false).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let (code, _) = pop.send(&id, &pop.ada, false).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // A printer not on the tower.
    let (code, body) = pop
        .request(
            Method::POST,
            &format!("/api/prints/{id}/send"),
            &pop.grace,
            LOCAL,
            Some(json!({"printer": pop.fake.id("mk4")})),
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{body}");
    // A busy printer.
    pop.printer
        .set(json!({"print_stats": {"state": "printing", "filename": "someone_elses.gcode"}}));
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "The Voron 2.4 is printing, so it can't take a print now."
    );
    assert!(pop.uploads().is_empty());
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);
}

#[tokio::test]
async fn a_print_on_the_bed_blocks_until_it_is_cleared() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let done = PrinterState {
        status: PrinterStatus::Done,
        job: Some(Job {
            name: "gear_housing.gcode".into(),
            owner: Some("Sam Lee".into()),
        }),
        ..PrinterState::offline()
    };
    pop.state.beds.observe(&pop.voron, &done).await.unwrap();
    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .starts_with("Bed: Sam's gear_housing is still on the bed.")
    );
    pop.state
        .beds
        .clear(
            &pop.voron,
            "Voron 2.4",
            &Actor {
                id: None,
                name: Some("Sam".into()),
            },
        )
        .await
        .unwrap();
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_sliced_3mf_sends_its_plates_gcode_to_a_klipper_printer() {
    let pop = pop("Ender-3 V2", "").await;
    let id = pop
        .store(
            &pop.grace,
            "bracket.gcode.3mf",
            "orcaslicer-ender3v2.gcode.3mf",
        )
        .await;
    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["sent_as"], "bracket.gcode");
    let sent = pop.printer.files().remove("bracket.gcode").unwrap();
    assert!(!sent.starts_with(b"PK"), "G-code, not the archive");
    assert_eq!(
        pop_gcode::read(&sent).printer_model.as_deref(),
        Some("Creality Ender-3 V2")
    );
    // The G-code taken out is not left behind.
    let left: Vec<_> = std::fs::read_dir(pop.dir.path().join(prints::UPLOADS_DIR))
        .map(|d| d.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn a_print_is_sent_once_and_kept_while_it_goes() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    // Held for its send: not sent again, deleted, or expired meanwhile.
    sqlx::query("UPDATE prints SET sending_at = strftime('%s','now') WHERE id = ?")
        .bind(&id)
        .execute(&pop.db)
        .await
        .unwrap();
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "That print is being sent already.");
    let (code, body) = pop
        .request(
            Method::DELETE,
            &format!("/api/prints/{id}"),
            &pop.grace,
            LOCAL,
            None,
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    // Overdue, it still is not expired while it goes.
    sqlx::query("UPDATE prints SET expires_at = 1 WHERE id = ?")
        .bind(&id)
        .execute(&pop.db)
        .await
        .unwrap();
    let now = pop_server::users::now();
    assert_eq!(
        prints::expire(&pop.db, &pop.dir.path().join(backup::FILES_DIR), now)
            .await
            .unwrap(),
        0
    );
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);
    assert!(pop.uploads().is_empty());
    // One held by a POP stopped mid-send is free after ten minutes.
    sqlx::query("UPDATE prints SET sending_at = sending_at - 601 WHERE id = ?")
        .bind(&id)
        .execute(&pop.db)
        .await
        .unwrap();
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn two_sends_at_once_send_it_once() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let (a, b) = tokio::join!(
        pop.send(&id, &pop.grace, false),
        pop.send(&id, &pop.grace, false)
    );
    let ok = [&a, &b].iter().filter(|r| r.0 == StatusCode::OK).count();
    assert_eq!(ok, 1, "{a:?} {b:?}");
    assert_eq!(pop.uploads().len(), 1, "{:?}", pop.printer.asked());
    assert_eq!(pop.sends().await.len(), 1);
}

#[tokio::test]
async fn a_printer_held_for_someones_turn_is_theirs_to_send_to() {
    let pop = pop("MK4S", "").await;
    let mine = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let his = pop
        .store(&pop.alan, "his.gcode", "prusaslicer-mk4s.gcode")
        .await;
    // Alan's turn (#46), held for five minutes.
    sqlx::query(
        "INSERT INTO printer_lines (printer, user_id, joined_at, turn_until) VALUES (?, ?, 0, ?)",
    )
    .bind(&pop.voron)
    .bind(pop.alan.user.id)
    .bind(pop_server::users::now() + 300)
    .execute(&pop.db)
    .await
    .unwrap();
    let (code, body) = pop.send(&mine, &pop.grace, false).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "The Voron 2.4 is held for alan, whose turn it is. Join its line to be next."
    );
    assert!(pop.uploads().is_empty());
    // His to send to; sent, his turn is taken.
    let (code, body) = pop.send(&his, &pop.alan, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM printer_lines")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_member_sees_their_own_prints_running_and_no_one_elses() {
    let pop = pop("MK4S", "").await;
    let mine = |who: &'static str| {
        let pop = &pop;
        async move {
            let who = if who == "grace" {
                &pop.grace
            } else {
                &pop.alan
            };
            let (code, body) = pop
                .request(Method::GET, "/api/me/printing", who, REMOTE, None)
                .await;
            assert_eq!(code, StatusCode::OK, "{body}");
            body.as_array()
                .unwrap()
                .iter()
                .map(|p| p["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert!(mine("grace").await.is_empty());
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    assert_eq!(pop.send(&id, &pop.grace, false).await.0, StatusCode::OK);
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    assert_eq!(
        mine("grace").await,
        ["Voron 2.4"],
        "from anywhere: it is hers"
    );
    assert!(mine("alan").await.is_empty());
    // Done, it is still hers until the printer moves on.
    pop.printer
        .set(json!({"print_stats": {"state": "complete"}}));
    pop.until("done", |p| p.state.status == PrinterStatus::Done)
        .await;
    assert_eq!(mine("grace").await, ["Voron 2.4"]);
    // A print started at the printer is not.
    pop.printer
        .set(json!({"print_stats": {"state": "printing", "filename": "at_the_printer.gcode"}}));
    pop.until("printing another", |p| {
        p.state
            .job
            .as_ref()
            .is_some_and(|j| j.name == "at_the_printer.gcode")
    })
    .await;
    assert!(mine("grace").await.is_empty());
    // Nor is the next member's, though its file has the same name: the last
    // print sent is whose it is.
    pop.printer
        .set(json!({"print_stats": {"state": "standby", "filename": ""}}));
    pop.until("idle", |p| p.state.status == PrinterStatus::Idle)
        .await;
    pop.state
        .beds
        .clear(
            &pop.voron,
            "Voron 2.4",
            &Actor {
                id: None,
                name: Some("Sam".into()),
            },
        )
        .await
        .unwrap();
    let his = pop
        .store(&pop.alan, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    assert_eq!(pop.send(&his, &pop.alan, false).await.0, StatusCode::OK);
    pop.until("printing his", |p| {
        p.state.status == PrinterStatus::Printing
    })
    .await;
    assert_eq!(mine("alan").await, ["Voron 2.4"]);
    assert!(mine("grace").await.is_empty(), "same name, his print");
}

#[tokio::test]
async fn a_print_sent_through_octoprint_is_named_as_its_owners_under_octoprints_name() {
    // OctoPrint tidies a name it is given (#29): the tower must still know
    // whose print it is, by the name OctoPrint reports.
    let pop = pop("MK4S", "").await;
    let octo = pop_printers::fakes::octoprint::FakeOctoPrint::start().await;
    pop.fake.edit(&pop.voron, "connection", "octoprint");
    pop.fake.edit(&pop.voron, "address", &octo.url());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while octo.asked().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the runner never moved to OctoPrint"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    pop.until("idle on OctoPrint", |p| {
        p.state.status == PrinterStatus::Idle
    })
    .await;
    let id = pop
        .store(&pop.grace, "my plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["sent_as"], "my_plate.gcode", "as OctoPrint named it");
    assert!(octo.files().contains_key("my_plate.gcode"));
    pop.until("printing grace's", |p| {
        p.state.job.as_ref().and_then(|j| j.owner.as_deref()) == Some("grace")
    })
    .await;
}

#[tokio::test]
async fn binary_gcode_goes_only_to_a_printer_that_prints_it() {
    // #206: a Klipper printer prints text G-code; a Prusa printer, through
    // PrusaLink, prints .bgcode. POP converts nothing.
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.bgcode", "prusaslicer-mk4s.bgcode")
        .await;
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "The Voron 2.4 prints text G-code, and this is binary G-code (.bgcode). Slice it again with binary G-code off, or send it to a Prusa printer."
    );
    assert!(pop.uploads().is_empty());
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.bgcode"]);

    let link = pop_printers::fakes::prusalink::FakePrusaLink::start().await;
    pop.fake.edit(&pop.voron, "connection", "prusalink");
    pop.fake.edit(&pop.voron, "address", &link.url());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while link.asked().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the runner never moved to PrusaLink"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    pop.until("idle on PrusaLink", |p| {
        p.state.status == PrinterStatus::Idle
    })
    .await;
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        link.files()["usb/plate.bgcode"],
        fixture("prusaslicer-mk4s.bgcode"),
        "sent whole, as it was uploaded"
    );
}

#[tokio::test]
async fn todays_numbers_count_what_was_sent_what_needed_a_hand_and_its_filament() {
    let pop = pop("MK4S", "").await;
    let numbers = |since: i64| {
        let pop = &pop;
        async move {
            let (code, body) = pop
                .request(
                    Method::GET,
                    &format!("/api/admin/numbers?today={since}&week=0"),
                    &pop.ada,
                    REMOTE,
                    None,
                )
                .await;
            assert_eq!(code, StatusCode::OK, "{body}");
            body
        }
    };
    assert_eq!(
        numbers(0).await["today"],
        json!({"started": 0, "needed_hand": 0, "grams": 0.0})
    );
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    assert_eq!(pop.send(&id, &pop.grace, false).await.0, StatusCode::OK);
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    // The fixture says 0.96 g.
    assert_eq!(
        numbers(0).await["today"],
        json!({"started": 1, "needed_hand": 0, "grams": 0.96})
    );
    // It stops for a hand: counted once, however long it waits.
    pop.printer
        .set(json!({"print_stats": {"state": "error", "message": "Heater extruder not heating"}}));
    pop.until("needing a hand", |p| {
        p.state.status == PrinterStatus::NeedsHand
    })
    .await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while numbers(0).await["today"]["needed_hand"] != 1 {
        assert!(tokio::time::Instant::now() < deadline, "never counted");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let n = numbers(0).await;
    assert_eq!(n["today"]["needed_hand"], 1);
    assert_eq!(n["week"], n["today"]);
    // Before today began, by the desk's clock: none of it.
    let later = pop_server::users::now() + 60;
    let n = numbers(later).await;
    assert_eq!(n["today"]["started"], 0);
    assert_eq!(
        n["week"]["started"], 1,
        "the week counts from its own start"
    );
    // Only an admin's.
    let (code, _) = pop
        .request(
            Method::GET,
            "/api/admin/numbers?today=0&week=0",
            &pop.grace,
            LOCAL,
            None,
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
}

/// Every personal message kept (#62): (to, kind, title, body, urgency, key).
type Kept = (i64, String, String, Option<String>, String, String);

async fn kept(db: &SqlitePool) -> Vec<Kept> {
    sqlx::query_as(
        "SELECT user_id, kind, title, body, urgency, dedupe_key FROM messages ORDER BY id",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

async fn until_kept(db: &SqlitePool, n: usize) -> Vec<Kept> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let k = kept(db).await;
        if k.len() >= n {
            return k;
        }
        assert!(tokio::time::Instant::now() < deadline, "only {k:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn messages(pop: &Pop) -> pop_server::messages::Messages {
    // Kept for a relay this test never asks: tests/messages.rs hands them over.
    pop_server::messages::Messages::new(
        pop.db.clone(),
        pop_server::sign_in::SignIns::new(vec![], ""),
        "css",
        "",
    )
}

#[tokio::test]
async fn a_member_who_asked_is_told_when_their_print_needs_a_hand_and_when_its_done() {
    let mut pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let tell = |on: bool| Some(json!({"on": on}));
    let uri = format!("/api/prints/{id}/tell-me");
    // With no personal messages, there's nothing to ask for.
    let (_, body) = pop
        .request(Method::GET, "/api/prints", &pop.grace, LOCAL, None)
        .await;
    assert_eq!(body[0]["tell_me"], Value::Null);
    let (code, body) = pop
        .request(Method::PUT, &uri, &pop.grace, LOCAL, tell(true))
        .await;
    assert_eq!(
        (code, body["error"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("POP doesn't send personal messages here, so it can't tell you.")
        )
    );

    pop.app = router(pop.state.clone().with_messages("CS:S"));
    let (_, body) = pop
        .request(Method::GET, "/api/prints", &pop.grace, LOCAL, None)
        .await;
    assert_eq!(body[0]["tell_me"], false);
    // Only she may ask, for her own.
    for who in [&pop.alan, &pop.ada] {
        let (code, _) = pop.request(Method::PUT, &uri, who, LOCAL, tell(true)).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{}", who.user.name);
    }
    let audited: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    let (code, body) = pop
        .request(Method::PUT, &uri, &pop.grace, LOCAL, tell(true))
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT, "{body}");
    // Her wish about her own print: not an audit entry.
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(after, audited);
    let (_, body) = pop
        .request(
            Method::GET,
            &format!("/api/prints/{id}"),
            &pop.grace,
            LOCAL,
            None,
        )
        .await;
    assert_eq!(body["tell_me"], true);

    let _tell = pop_server::tell::spawn(pop.tower.clone(), pop.db.clone(), messages(&pop));
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(kept(&pop.db).await.is_empty(), "printing: nothing to tell");

    pop.printer
        .set(json!({"print_stats": {"state": "error", "message": "Heater extruder not heating"}}));
    pop.until("needing a hand", |p| {
        p.state.status == PrinterStatus::NeedsHand
    })
    .await;
    let hand = until_kept(&pop.db, 1).await;
    pop.printer
        .set(json!({"print_stats": {"state": "complete"}}));
    pop.until("done", |p| p.state.status == PrinterStatus::Done)
        .await;
    let both = until_kept(&pop.db, 2).await;
    assert_eq!(both[0], hand[0]);
    let grace = pop.grace.user.id;
    let (to, kind, title, body, urgency, key) = &both[0];
    assert_eq!(
        (
            *to,
            kind.as_str(),
            title.as_str(),
            urgency.as_str(),
            key.as_str()
        ),
        (
            grace,
            "print.needs_hand",
            "Your print needs a hand",
            "high",
            "hand:1"
        )
    );
    let body = body.as_deref().unwrap();
    assert!(
        body.starts_with("plate.gcode on the Voron 2.4 has stopped: "),
        "{body}"
    );
    assert_eq!(
        both[1],
        (
            grace,
            "print.done".into(),
            "Your print is done".into(),
            Some("plate.gcode is done on the Voron 2.4: it's on the bed for you.".into()),
            "normal".into(),
            "done:1".into()
        )
    );
    // Seen again and again: told once each.
    pop.printer
        .set(json!({"print_stats": {"state": "error", "message": "Again"}}));
    pop.until("needing a hand again", |p| {
        p.state.status == PrinterStatus::NeedsHand
    })
    .await;
    pop.printer
        .set(json!({"print_stats": {"state": "complete"}}));
    pop.until("done again", |p| p.state.status == PrinterStatus::Done)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(kept(&pop.db).await.len(), 2);
}

#[tokio::test]
async fn a_member_who_did_not_ask_is_not_told() {
    let mut pop = pop("MK4S", "").await;
    pop.app = router(pop.state.clone().with_messages("CS:S"));
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    // Asked, then not.
    let uri = format!("/api/prints/{id}/tell-me");
    for on in [true, false] {
        let (code, _) = pop
            .request(
                Method::PUT,
                &uri,
                &pop.grace,
                LOCAL,
                Some(json!({"on": on})),
            )
            .await;
        assert_eq!(code, StatusCode::NO_CONTENT);
    }
    let _tell = pop_server::tell::spawn(pop.tower.clone(), pop.db.clone(), messages(&pop));
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    let tell_me: bool = sqlx::query_scalar("SELECT tell_me FROM sends")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert!(!tell_me);
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    pop.printer
        .set(json!({"print_stats": {"state": "complete"}}));
    // Done on the tower first, then time for a message that must not come.
    pop.until("done", |p| p.state.status == PrinterStatus::Done)
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(kept(&pop.db).await.is_empty());
}

#[tokio::test]
async fn one_prints_wish_is_not_taken_for_a_later_print_of_the_same_name() {
    let mut pop = pop("MK4S", "").await;
    pop.app = router(pop.state.clone().with_messages("CS:S"));
    let _tell = pop_server::tell::spawn(pop.tower.clone(), pop.db.clone(), messages(&pop));
    // Grace asks, sends, and cancels it at the printer: never done.
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let uri = format!("/api/prints/{id}/tell-me");
    let (code, _) = pop
        .request(
            Method::PUT,
            &uri,
            &pop.grace,
            LOCAL,
            Some(json!({"on": true})),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    assert_eq!(pop.send(&id, &pop.grace, false).await.0, StatusCode::OK);
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    pop.printer
        .set(json!({"print_stats": {"state": "cancelled"}}));
    pop.until("cancelled", |p| p.state.status == PrinterStatus::Idle)
        .await;
    pop.state
        .beds
        .clear(&pop.voron, "Voron 2.4", &Actor::command_line())
        .await
        .unwrap();
    // Alan sends a print of the same name, and didn't ask.
    let id = pop
        .store(&pop.alan, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    assert_eq!(pop.send(&id, &pop.alan, false).await.0, StatusCode::OK);
    assert_eq!(pop.sends().await.len(), 2);
    pop.until("printing alan's", |p| {
        p.state.status == PrinterStatus::Printing
            && p.state.job.as_ref().and_then(|j| j.owner.as_deref()) == Some("alan")
    })
    .await;
    pop.printer
        .set(json!({"print_stats": {"state": "complete", "filename": "plate.gcode"}}));
    pop.until("done", |p| p.state.status == PrinterStatus::Done)
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        kept(&pop.db).await.is_empty(),
        "grace's wish went with her print"
    );
}

/// Point the Voron's sends at a fake Bambu printer (#32).
fn bambu_sends(pop: &Pop, fake: &pop_printers::fakes::bambu::FakeBambu) {
    let (host, port, ftps) = (fake.host(), fake.port(), fake.ftps_port());
    let pins: Arc<dyn pop_printers::bambu::PinStore> =
        Arc::new(pop_printers::bambu::MemoryPins::default());
    pop.state.senders.set(
        &pop.voron,
        Some(Arc::new(move || {
            let mut b = pop_printers::bambu::Bambu::new(
                host.clone(),
                "01S00C123456789",
                "12345678",
                pins.clone(),
            );
            b.port = port;
            b.ftps_port = ftps;
            Box::new(b) as Box<dyn pop_printers::Driver>
        })),
    );
}

#[tokio::test]
async fn a_bambu_printer_is_sent_the_3mf_whole_and_starts_the_chosen_plate() {
    let pop = pop("Ender-3 V2", "").await;
    let fake = pop_printers::fakes::bambu::FakeBambu::start("01S00C123456789", "12345678").await;
    bambu_sends(&pop, &fake);
    let id = pop
        .store(
            &pop.grace,
            "bracket.gcode.3mf",
            "orcaslicer-ender3v2.gcode.3mf",
        )
        .await;
    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["sent_as"], "bracket.gcode.3mf");
    assert_eq!(
        fake.files()["bracket.gcode.3mf"],
        fixture("orcaslicer-ender3v2.gcode.3mf"),
        "the archive, whole"
    );
    let start = fake
        .requests()
        .into_iter()
        .find(|r| r.pointer("/print/command").and_then(Value::as_str) == Some("project_file"))
        .unwrap();
    assert_eq!(start["print"]["param"], "Metadata/plate_1.gcode");
    assert_eq!(
        pop.sends().await,
        [(
            "grace".into(),
            "Voron 2.4".into(),
            "bracket.gcode.3mf".into(),
            false
        )]
    );
}

#[tokio::test]
async fn a_bambu_printer_is_not_sent_plain_g_code() {
    let pop = pop("MK4S", "").await;
    let fake = pop_printers::fakes::bambu::FakeBambu::start("01S00C123456789", "12345678").await;
    bambu_sends(&pop, &fake);
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "The Voron 2.4 is a Bambu printer, and POP sends it only a sliced .gcode.3mf. Export the plate from Bambu Studio or OrcaSlicer as a .gcode.3mf and send that."
    );
    assert!(fake.ftp_commands().is_empty(), "nothing sent");
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);
}

#[tokio::test]
async fn a_print_sent_is_drawn_as_it_builds_from_where_the_printer_is_in_its_file() {
    let pop = pop("MK4S", "").await;
    let gcode = fixture("prusaslicer-mk4s.gcode");
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let drawing_of = |who: &Account| {
        let uri = format!("/api/printers/{}/drawing", pop.voron);
        let cookie = who.cookie.clone();
        let app = pop.app.clone();
        async move {
            let mut req = Request::builder()
                .uri(uri)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            req.extensions_mut()
                .insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
            let res = app.oneshot(req).await.unwrap();
            let code = res.status();
            (code, res.into_body().collect().await.unwrap().to_bytes())
        }
    };
    // Before it is sent, the printer is on no print of POP's.
    assert_eq!(drawing_of(&pop.alan).await.0, StatusCode::NOT_FOUND);
    let (code, body) = pop.send(&id, &pop.grace, false).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    pop.until("printing", |p| p.state.status == PrinterStatus::Printing)
        .await;
    // Anyone who may see the tower is sent its drawing: the file's own,
    // ten layers.
    let (code, bytes) = drawing_of(&pop.alan).await;
    assert_eq!(code, StatusCode::OK);
    let d = Drawing::decode(&bytes, Limits::default()).unwrap();
    assert_eq!(d.layers.len(), 10);
    assert_eq!(d, Drawing::read(&gcode, Limits::default()).unwrap());
    // Partway along its fourth layer, by its place in the file.
    let (start, end) = (d.layers[3].offset, d.layers[4].offset);
    pop.printer.set(
        json!({"virtual_sdcard": {"progress": 0.4, "file_position": start + (end - start) / 2}}),
    );
    let p = pop
        .until("on its fourth layer", |p| {
            p.drawing.is_some_and(|d| d.layer == 3)
        })
        .await;
    let now = p.drawing.unwrap();
    assert_eq!(now.layers, 10);
    assert!(now.fraction > 0.05 && now.fraction < 0.95, "{now:?}");
    assert!(
        now.nozzle.is_some() && !now.approximate && !now.stopped,
        "{now:?}"
    );
    // Paused, it stops.
    pop.printer.set(json!({"print_stats": {"state": "paused"}}));
    pop.until("stopped", |p| p.drawing.is_some_and(|d| d.stopped))
        .await;
    // Done, it is drawn whole; then a print started at the printer itself
    // is none of POP's to draw.
    pop.printer
        .set(json!({"print_stats": {"state": "complete"}}));
    let p = pop
        .until("done", |p| p.state.status == PrinterStatus::Done)
        .await;
    let whole = p.drawing.unwrap();
    assert_eq!(
        (whole.layer, whole.fraction, whole.stopped),
        (9, 1.0, false)
    );
    pop.printer
        .set(json!({"print_stats": {"state": "printing", "filename": "at_the_printer.gcode"}}));
    let p = pop
        .until("printing the other", |p| {
            p.state.job.as_ref().map(|j| j.name.as_str()) == Some("at_the_printer.gcode")
        })
        .await;
    assert_eq!(p.drawing, None);
    assert_eq!(drawing_of(&pop.alan).await.0, StatusCode::NOT_FOUND);
}

// ---- using filament when a print is sent (#78) -------------------------------

/// What the sends table says of the last send: its spool, grams, owed.
async fn last_spool(db: &SqlitePool) -> (Option<String>, Option<i64>, i64) {
    sqlx::query_as("SELECT spool, spool_grams, spool_owed FROM sends ORDER BY id DESC LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_print_takes_what_it_uses_from_its_spool_before_it_starts() {
    let pop = pop_with("MK4S", "", true).await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let coral = pop.fake.id("filament.coral").to_owned();
    assert_eq!(pop.fake.stock(&coral), Some(680));

    // Where POP reads filament, a print that says what it uses must say
    // which spool it is from.
    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("which spool"),
        "{body}"
    );
    assert!(
        pop.printer.files().is_empty(),
        "nothing sent to the printer"
    );

    // A spool that isn't one, and one of another material, are refused.
    let (code, body) = pop
        .request(
            Method::POST,
            &format!("/api/prints/{id}/send"),
            &pop.grace,
            LOCAL,
            Some(json!({"printer": pop.voron, "carry_on": true, "spool": pop.fake.id("filament.holder")})),
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{body}");
    let (code, body) = pop.send_from(&id, &pop.grace, "blue").await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["error"],
        "That spool is PETG, and this print is sliced for PLA."
    );
    assert_eq!(pop.fake.stock(pop.fake.id("filament.blue")), Some(1000));
    assert!(
        pop.printer.files().is_empty(),
        "nothing sent to the printer"
    );

    // Its 0.96 g, rounded up, is taken from Coral in BAM!, and it prints.
    let (code, body) = pop.send_from(&id, &pop.grace, "coral").await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(pop.fake.stock(&coral), Some(679));
    assert!(pop.printer.files().contains_key("plate.gcode"), "printing");
    // Taken before the printer was told: BAM! heard first.
    let reqs = pop.fake.requests();
    assert!(
        reqs.iter()
            .any(|r| r == &format!("POST /api/v1/assets/{coral}/quantity")),
        "{reqs:?}"
    );
    assert_eq!(last_spool(&pop.db).await, (Some(coral.clone()), Some(1), 0));

    // And Coral is remembered as on the Voron, for the next print.
    let (code, body) = pop
        .request(
            Method::GET,
            &format!("/api/printers/{}/spool", pop.voron),
            &pop.grace,
            LOCAL,
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body, json!({ "spool": coral }));
}

#[tokio::test]
async fn a_spool_without_enough_refuses_the_print_and_says_how_much_is_left() {
    let pop = pop_with("MK4S", "", true).await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let coral = pop.fake.id("filament.coral").to_owned();
    // Used in BAM! since POP last read it: BAM! is what decides.
    pop.fake.set_stock(&coral, 0);
    let (code, body) = pop.send_from(&id, &pop.grace, "coral").await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["short"],
        json!({"spool": coral, "material": "PLA", "color": "Coral", "needed": 1, "left": 0})
    );
    assert_eq!(
        body["error"],
        "The print needs about 1 g, and the spool has 0 g left."
    );
    assert!(
        pop.printer.files().is_empty(),
        "nothing sent to the printer"
    );
    assert_eq!(pop.fake.stock(&coral), Some(0));
    // Still waiting, to send again.
    assert_eq!(pop.waiting(&pop.grace).await, ["plate.gcode"]);
}

#[tokio::test]
async fn a_print_the_printer_refuses_gives_its_filament_back() {
    let pop = pop_with("MK4S", "", true).await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let coral = pop.fake.id("filament.coral").to_owned();
    pop.printer.refuse_starts(Some("Klippy Disconnected"));
    let (code, body) = pop.send_from(&id, &pop.grace, "coral").await;
    assert_ne!(code, StatusCode::OK, "{body}");
    // Taken, then given back.
    assert_eq!(
        pop.fake
            .requests()
            .iter()
            .filter(|r| *r == &format!("POST /api/v1/assets/{coral}/quantity"))
            .count(),
        2
    );
    assert_eq!(pop.fake.stock(&coral), Some(680));
}

#[tokio::test]
async fn a_bam_that_cant_be_asked_doesnt_stop_the_print_and_is_paid_later() {
    let pop = pop_with("MK4S", "", true).await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let coral = pop.fake.id("filament.coral").to_owned();
    pop.fake.forbid_stock(true);
    let (code, body) = pop.send_from(&id, &pop.grace, "coral").await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(pop.printer.files().contains_key("plate.gcode"), "printing");
    assert_eq!(pop.fake.stock(&coral), Some(680));
    assert_eq!(last_spool(&pop.db).await, (Some(coral.clone()), Some(1), 1));

    // Still owed while BAM! won't take it.
    let source = pop.state.filament.clone().unwrap();
    assert_eq!(
        pop_server::filament::take_owed(&source, &pop.db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(last_spool(&pop.db).await.2, 1);
    // Taken once it will.
    pop.fake.forbid_stock(false);
    assert_eq!(
        pop_server::filament::take_owed(&source, &pop.db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(pop.fake.stock(&coral), Some(679));
    assert_eq!(last_spool(&pop.db).await.2, 0);
    // And only once.
    assert_eq!(
        pop_server::filament::take_owed(&source, &pop.db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(pop.fake.stock(&coral), Some(679));
}

#[tokio::test]
async fn an_owed_use_of_more_than_is_left_empties_the_spool() {
    let pop = pop_with("MK4S", "", true).await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let coral = pop.fake.id("filament.coral").to_owned();
    pop.fake.forbid_stock(true);
    let (code, body) = pop.send_from(&id, &pop.grace, "coral").await;
    assert_eq!(code, StatusCode::OK, "{body}");
    // A bigger print than BAM! has left by the time it can be asked: owed
    // 500 g of a spool down to 200 g, the print used what was left.
    sqlx::query("UPDATE sends SET spool_grams = 500")
        .execute(&pop.db)
        .await
        .unwrap();
    pop.fake.set_stock(&coral, 200);
    pop.fake.forbid_stock(false);
    let source = pop.state.filament.clone().unwrap();
    assert_eq!(
        pop_server::filament::take_owed(&source, &pop.db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(pop.fake.stock(&coral), Some(0));
    assert_eq!(last_spool(&pop.db).await.2, 0);
}

#[tokio::test]
async fn without_filament_a_print_names_no_spool_and_nothing_is_taken() {
    let pop = pop("MK4S", "").await;
    let id = pop
        .store(&pop.grace, "plate.gcode", "prusaslicer-mk4s.gcode")
        .await;
    let (code, body) = pop.send(&id, &pop.grace, true).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(last_spool(&pop.db).await, (None, None, 0));
    assert!(
        !pop.fake.requests().iter().any(|r| r.ends_with("/quantity")),
        "{:?}",
        pop.fake.requests()
    );
}
