//! Filament from BAM! (#76): the spools in BAM!'s filament category and its
//! subcategories, read live, as `GET /api/filament` shows them.
//!
//! Against the fake BAM! serving what a real BAM! v0.20.1 answered
//! (tests/recordings/v0.20.1/filament.json): PLA Black 1 and 2 and PLA
//! Coral in a PLA subcategory, PLA Silk Gold in PLA's own Silk
//! subcategory, PETG Blue in the category itself, PETG White
//! archived, a TPU spool weighed in metres, and a spool holder with no stock.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use ::tower::ServiceExt as _;
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_integrations::{
    bam::Bam,
    fakes::bam::{FakeBam, TOKEN},
    sync::{self, Watch},
};
use pop_server::{
    AppState,
    api::{Bought, Filament, Role, Spool},
    assets::Embedded,
    audit::Actor,
    config::{self, FilamentFields},
    db,
    filament::FilamentSource,
    router,
    users::{self, NewAccount},
};
use serde_json::Value;

const RECORDING: &str =
    include_str!("../../pop-integrations/tests/recordings/v0.20.1/filament.json");

/// A machine at the space, while a kiosk vouches for its network.
const LOCAL: &str = "192.168.1.20:5000";
/// Somewhere else on the internet.
const ONLINE: &str = "203.0.113.9:5000";

struct Pop {
    app: Router,
    db: sqlx::SqlitePool,
    fake: FakeBam,
    view: tokio::sync::watch::Receiver<pop_integrations::sync::View>,
    member: String,
    admin: String,
    _dir: tempfile::TempDir,
}

async fn pop() -> Pop {
    pop_adding(false).await
}

/// POP, with `[filament] add_spools` as `adding` (#259).
async fn pop_adding(adding: bool) -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let fake = FakeBam::start(RECORDING).await;
    let (view, _) = sync::spawn_watch(
        Bam::new(fake.url(), TOKEN).unwrap(),
        Watch::filament(fake.id("filament")),
        sync::Options {
            first_retry: Duration::from_millis(50),
            ..sync::Options::default()
        },
    );
    let u = users::create(
        &db,
        NewAccount {
            username: "grace",
            name: "Grace",
            role: Role::Member,
            password: "a long enough password",
        },
        &Actor::command_line(),
    )
    .await
    .unwrap();
    let member = format!(
        "pop_session={}",
        users::start_session(&db, &u, false).await.unwrap()
    );
    let source = FilamentSource {
        view: view.clone(),
        fields: FilamentFields::default(),
        client: Some(Bam::new(fake.url(), TOKEN).unwrap()),
        category: fake.id("filament").to_owned(),
        adding,
    };
    let a = users::create(
        &db,
        NewAccount {
            username: "ada",
            name: "Ada",
            role: Role::Admin,
            password: "a long enough password",
        },
        &Actor::command_line(),
    )
    .await
    .unwrap();
    let admin = format!(
        "pop_session={}",
        users::start_session(&db, &a, false).await.unwrap()
    );
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_filament(source.clone());
    pop_server::filament::spawn_publisher(source, state.events.clone());
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        std::time::Instant::now(),
    );
    Pop {
        db,
        app: router(state),
        fake,
        view,
        member,
        admin,
        _dir: dir,
    }
}

impl Pop {
    async fn get(&self, from: &str, cookie: Option<&str>) -> (StatusCode, Value) {
        get(&self.app, "/api/filament", from, cookie).await
    }

    /// The filament, once it is read and `ready` says so.
    async fn until(&self, what: &str, ready: impl Fn(&Filament) -> bool) -> Filament {
        for _ in 0..200 {
            let (code, body) = self.get(LOCAL, None).await;
            if code == StatusCode::OK {
                let f: Filament = serde_json::from_value(body).unwrap();
                if ready(&f) {
                    return f;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the filament never came to say {what}");
    }

    fn spool<'a>(&self, f: &'a Filament, name: &str) -> &'a Spool {
        f.spools
            .iter()
            .find(|s| s.id == self.fake.id(name))
            .unwrap_or_else(|| panic!("no spool {name} in {f:?}"))
    }
}

async fn get(app: &Router, uri: &str, from: &str, cookie: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder().uri(uri);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let mut req = req.body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
    let res = app.clone().oneshot(req).await.unwrap();
    let code = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn the_spools_are_read_from_the_category_and_its_subcategories() {
    let pop = pop().await;
    let f = pop.until("its spools", |f| !f.spools.is_empty()).await;
    assert!(f.live, "{f:?}");
    assert_eq!(f.error, None);
    // The subcategory's three, its subcategory's one, and the category's
    // own one, by material, color and name; never the archived spool.
    let names: Vec<&str> = f.spools.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "PETG Blue",
            "PLA Black 1",
            "PLA Black 2",
            "PLA Coral",
            "PLA Silk Gold"
        ]
    );
    assert_eq!(
        *pop.spool(&f, "coral"),
        Spool {
            id: pop.fake.id("coral").into(),
            name: "PLA Coral".into(),
            material: Some("PLA".into()),
            color: Some("Coral".into()),
            brand: Some("Polymaker".into()),
            bought: Some(Bought::Communal),
            swatch: None,
            tare: None,
            // 800, less the 120 a print used before POP looked.
            grams: 680,
            running_low: false,
        }
    );
    let black = pop.spool(&f, "black_1");
    assert_eq!(black.bought, Some(Bought::Space));
    assert_eq!(black.brand.as_deref(), Some("Prusament"));
    // A field left empty is none, not "".
    let blue = pop.spool(&f, "blue");
    assert_eq!((blue.brand.clone(), blue.bought), (None, None));
    // What POP can't weigh is named, not taken for filament.
    assert_eq!(f.unweighed, ["Spool holder", "TPU Red"]);
}

#[tokio::test]
async fn a_spool_used_or_flagged_in_bam_is_followed_live() {
    let pop = pop().await;
    pop.until("its spools", |f| !f.spools.is_empty()).await;
    let coral = pop.fake.id("coral").to_owned();
    pop.fake.set_stock(&coral, 412);
    let f = pop
        .until("Coral's new weight", |f| {
            f.spools.iter().any(|s| s.id == coral && s.grams == 412)
        })
        .await;
    assert!(!pop.spool(&f, "coral").running_low);
    pop.fake.flag(&coral, true);
    pop.until("Coral running low", |f| {
        f.spools.iter().any(|s| s.id == coral && s.running_low)
    })
    .await;
    // Read again, live, for each: not waited out by the five-minute backstop.
    assert!(
        pop.fake.category_reads() >= 3 * 2 * 3,
        "{}",
        pop.fake.category_reads()
    );
}

#[tokio::test]
async fn anyone_at_the_space_or_any_member_sees_it_but_not_a_stranger_online() {
    let pop = pop().await;
    pop.until("its spools", |f| !f.spools.is_empty()).await;
    assert_eq!(pop.get(LOCAL, None).await.0, StatusCode::OK);
    assert_eq!(pop.get(ONLINE, Some(&pop.member)).await.0, StatusCode::OK);
    let (code, body) = pop.get(ONLINE, None).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED, "{body}");
    assert!(body.get("spools").is_none(), "{body}");
}

#[tokio::test]
async fn without_filament_set_there_is_none_and_it_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let state = AppState::new(db, Arc::new(Embedded)).with_access(config::Access {
        local_networks: vec!["192.168.1.0/24".parse().unwrap()],
        trusted_proxies: vec![],
    });
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        std::time::Instant::now(),
    );
    let (code, body) = get(&router(state), "/api/filament", LOCAL, None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert!(
        body["error"].as_str().unwrap().contains("[filament]"),
        "{body}"
    );
}

#[test]
fn a_spool_is_stock_in_grams_and_its_fields_are_as_mapped() {
    use pop_integrations::bam::{Asset, AssetCore, Stock};
    let asset = |unit: &str, values: &[(&str, &str)]| Asset {
        asset: AssetCore {
            id: "a1".into(),
            name: "Spool".into(),
            updated_at: "2026-12-02T00:00:00Z".into(),
            archived_at: None,
            stock: Some(Stock {
                quantity: 300,
                unit: unit.into(),
                low_stock_threshold: None,
                is_running_low: false,
            }),
        },
        categories: vec![],
        field_values: values
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        effective_fields: vec![],
    };
    let fields = FilamentFields {
        material: "mat".into(),
        color: "col".into(),
        brand: "make".into(),
        bought: "paid".into(),
        swatch: "hex".into(),
        tare: "empty".into(),
    };
    let s = pop_server::filament::spool(
        &asset(
            "g",
            &[
                ("mat", " PETG "),
                ("col", "Galaxy Black"),
                ("make", ""),
                ("paid", "Communal"),
                // The default keys, which these fields don't use.
                ("material", "PLA"),
            ],
        ),
        &fields,
    )
    .unwrap();
    assert_eq!(s.material.as_deref(), Some("PETG"));
    assert_eq!(s.color.as_deref(), Some("Galaxy Black"));
    assert_eq!(s.brand, None);
    assert_eq!(s.bought, Some(Bought::Communal));
    assert_eq!(s.grams, 300);
    // Anything but grams is not a spool POP can weigh.
    for unit in ["", "kg", "m", "G"] {
        assert_eq!(
            pop_server::filament::spool(&asset(unit, &[]), &fields),
            None,
            "{unit:?}"
        );
    }
    // Nor is "paid by me" anyone POP knows of.
    let s = pop_server::filament::spool(&asset("g", &[("paid", "me")]), &fields).unwrap();
    assert_eq!(s.bought, None);
}

#[tokio::test]
async fn healthz_says_when_the_filaments_live_connection_is_down() {
    let pop = pop().await;
    pop.until("its spools", |f| f.live).await;
    let (_, h) = get(&pop.app, "/healthz", ONLINE, None).await;
    assert_eq!(
        h["checks"]["bam_filament_live"],
        serde_json::json!({"ok": true}),
        "{h}"
    );
    pop.fake.refuse_live(true);
    pop.fake.drop_live();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while pop.view.borrow().live {
        assert!(tokio::time::Instant::now() < deadline, "never down");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (code, h) = get(&pop.app, "/healthz", ONLINE, None).await;
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(h["checks"]["bam_filament_live"]["ok"], false, "{h}");
    assert!(
        h["checks"]["bam_filament_live"]["error"]
            .as_str()
            .unwrap()
            .contains("last said"),
        "{h}"
    );
    // And the spools are still there, as BAM! last said, said to be stale.
    let (code, body) = pop.get(LOCAL, None).await;
    assert_eq!(code, StatusCode::OK);
    let f: Filament = serde_json::from_value(body).unwrap();
    assert!(!f.live && f.spools.len() == 5, "{f:?}");
}

#[test]
fn what_cant_be_weighed_is_named_in_order() {
    use pop_integrations::bam::{Asset, AssetCore};
    let thing = |name: &str| Asset {
        asset: AssetCore {
            id: name.into(),
            name: name.into(),
            updated_at: "2026-12-02T00:00:00Z".into(),
            archived_at: None,
            stock: None,
        },
        categories: vec![],
        field_values: Default::default(),
        effective_fields: vec![],
    };
    let view = pop_integrations::sync::View {
        assets: vec![thing("Spool holder"), thing("Dry box")],
        ..Default::default()
    };
    let f = pop_server::filament::filament(&view, &FilamentFields::default());
    assert!(f.spools.is_empty());
    assert_eq!(f.unweighed, ["Dry box", "Spool holder"]);
}

// ---- the stock every screen is sent (#77) ------------------------------------

fn spool(material: &str, color: &str, grams: i64) -> Spool {
    Spool {
        id: format!("{material}-{color}-{grams}"),
        name: format!("{material} {color}"),
        material: Some(material.into()),
        color: Some(color.into()),
        brand: None,
        bought: Some(Bought::Space),
        swatch: None,
        tare: None,
        grams,
        running_low: false,
    }
}

#[test]
fn the_stock_is_each_material_in_each_color_added_up() {
    let mut black_2 = spool("pla", "black ", 140);
    black_2.color = Some(" BLACK".into());
    black_2.running_low = true;
    black_2.swatch = Some("#2b2b2b".into());
    // After it, one that is neither running low nor the first with a swatch.
    let mut black_3 = spool("PLA", "Black", 50);
    black_3.swatch = Some("#111111".into());
    let mut coral = spool("PLA", "Coral", 680);
    coral.bought = Some(Bought::Communal);
    let mut coral_2 = spool("PLA", "Coral", 300);
    coral_2.bought = Some(Bought::Communal);
    let mut mixed = spool("PETG", "Blue", 1000);
    mixed.bought = None;
    let f = Filament {
        spools: vec![
            spool("PETG", "Blue", 500),
            mixed,
            spool("PLA", "Black", 950),
            black_2,
            black_3,
            coral,
            coral_2,
        ],
        unweighed: vec!["Spool holder".into()],
        live: true,
        error: None,
        adding: false,
    };
    let s = pop_server::filament::stock(&f);
    assert!(s.live);
    let got: Vec<_> = s
        .colors
        .iter()
        .map(|c| {
            (
                c.material.as_deref().unwrap(),
                c.color.as_deref().unwrap(),
                c.grams,
                c.spools,
                c.running_low,
                c.bought,
                c.swatch.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            // One says who paid and one doesn't: not said.
            ("PETG", "Blue", 1500, 2, false, None, None),
            // "black " and " BLACK" are Black, as the first spool says it;
            // one running low is the color running low, wherever it is; the
            // swatch is the first spool's that has one.
            (
                "PLA",
                "Black",
                1140,
                3,
                true,
                Some(Bought::Space),
                Some("#2b2b2b")
            ),
            ("PLA", "Coral", 980, 2, false, Some(Bought::Communal), None),
        ]
    );
}

#[test]
fn a_swatch_is_a_color_or_nothing() {
    use pop_integrations::bam::{Asset, AssetCore, Stock};
    let with = |hex: &str| Asset {
        asset: AssetCore {
            id: "a1".into(),
            name: "Spool".into(),
            updated_at: "2026-12-02T00:00:00Z".into(),
            archived_at: None,
            stock: Some(Stock {
                quantity: 300,
                unit: "g".into(),
                low_stock_threshold: None,
                is_running_low: false,
            }),
        },
        categories: vec![],
        field_values: [("swatch".to_owned(), hex.to_owned())].into(),
        effective_fields: vec![],
    };
    let swatch = |hex: &str| {
        pop_server::filament::spool(&with(hex), &FilamentFields::default())
            .unwrap()
            .swatch
    };
    assert_eq!(swatch(" #FF7F50 "), Some("#ff7f50".into()));
    for not in [
        "ff7f50",
        "#ff7f5",
        "#ff7f500",
        "#gg7f50",
        "coral",
        "",
        "#ff7f50\"><script>",
    ] {
        assert_eq!(swatch(not), None, "{not:?}");
    }
}

/// The stream's frames as JSON, from a screen at the space.
async fn frames(
    app: Router,
) -> impl FnMut() -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send>> {
    let mut req = Request::get("/api/events").body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    let res = app.oneshot(req).await.unwrap();
    let body = Arc::new(tokio::sync::Mutex::new(res.into_body()));
    move || {
        let body = body.clone();
        Box::pin(async move {
            let mut body = body.lock().await;
            loop {
                let f = tokio::time::timeout(Duration::from_secs(5), body.frame())
                    .await
                    .expect("an event in time")
                    .unwrap()
                    .unwrap();
                if let Some(d) = f.data_ref() {
                    let t = String::from_utf8_lossy(d).into_owned();
                    if let Some(json) = t.lines().find_map(|l| l.strip_prefix("data:")) {
                        return serde_json::from_str(json.trim()).unwrap();
                    }
                }
            }
        })
    }
}

#[tokio::test]
async fn every_screen_is_sent_the_stock_and_told_when_it_changes() {
    let pop = pop().await;
    pop.until("its spools", |f| f.spools.len() == 5).await;
    let mut next = frames(pop.app.clone()).await;
    let snap = next().await;
    assert_eq!(snap["type"], "snapshot", "{snap}");
    let coral = |colors: &Value| {
        colors
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["color"] == "Coral")
            .cloned()
            .unwrap()
    };
    let c = coral(&snap["data"]["filament"]["colors"]);
    assert_eq!(c["grams"], 680, "{snap}");
    assert_eq!(c["spools"], 1);
    // Nothing that names a spool goes out on the stream.
    let text = snap.to_string();
    assert!(
        !text.contains("PLA Coral") && !text.contains(pop.fake.id("coral")),
        "{text}"
    );

    // A use in BAM! reaches the screen, as an event of its own.
    let id = pop.fake.id("coral").to_owned();
    pop.fake.set_stock(&id, 500);
    let e = loop {
        let e = next().await;
        if e["type"] == "filament" && coral(&e["data"]["colors"])["grams"] == 500 {
            break e;
        }
    };
    assert_eq!(e["data"]["live"], true, "{e}");

    // An edit that changes nothing on the shelf is not sent: the next event
    // after it is the next real change.
    let blue = pop.fake.id("blue").to_owned();
    pop.fake.edit(&blue, "brand", "Overture");
    pop.until("PETG Blue's new brand", |f| {
        f.spools
            .iter()
            .any(|s| s.id == blue && s.brand.as_deref() == Some("Overture"))
    })
    .await;
    pop.fake.set_stock(&id, 400);
    let e = next().await;
    assert_eq!(e["type"], "filament", "{e}");
    assert_eq!(coral(&e["data"]["colors"])["grams"], 400, "{e}");
}

#[tokio::test]
async fn without_filament_the_snapshot_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let state = AppState::new(db, Arc::new(Embedded)).with_access(config::Access {
        local_networks: vec!["192.168.1.0/24".parse().unwrap()],
        trusted_proxies: vec![],
    });
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        std::time::Instant::now(),
    );
    let mut next = frames(router(state)).await;
    let snap = next().await;
    assert_eq!(snap["type"], "snapshot");
    assert_eq!(snap["data"]["filament"], Value::Null, "{snap}");
}

// ---- the "enough filament" check (#78) ----------------------------------------

fn plate(
    filaments: &[(Option<&str>, Option<f64>)],
    total: Option<f64>,
) -> pop_server::api::PrintPlate {
    pop_server::api::PrintPlate {
        index: 0,
        slicer: None,
        printer_model: None,
        nozzles_mm: vec![],
        estimated_seconds: None,
        filaments: filaments
            .iter()
            .enumerate()
            .map(|(i, (m, g))| pop_server::api::PrintFilament {
                slot: i as u32,
                material: m.map(str::to_owned),
                color: None,
                grams: *g,
            })
            .collect(),
        total_grams: total,
        has_thumbnail: false,
    }
}

#[test]
fn what_a_plate_needs_is_each_materials_grams_rounded_up() {
    use pop_server::checks::needs;
    let pla = Some("PLA".to_owned());
    // Each slot's grams by material, however it is spelled; rounded up.
    assert_eq!(
        needs(&plate(
            &[
                (Some("PLA"), Some(10.2)),
                (Some("PETG"), Some(3.0)),
                (Some(" pla "), Some(0.5))
            ],
            Some(13.7)
        )),
        [(pla.clone(), 11), (Some("PETG".into()), 3)]
    );
    // No slot says its grams: the plate's total, under its one material.
    assert_eq!(
        needs(&plate(&[(Some("PLA"), None)], Some(0.96))),
        [(pla.clone(), 1)]
    );
    assert_eq!(
        needs(&plate(
            &[(Some("PLA"), None), (Some("pla"), None)],
            Some(5.0)
        )),
        [(pla, 5)]
    );
    // Two materials and only a total: which isn't said.
    assert_eq!(
        needs(&plate(
            &[(Some("PLA"), None), (Some("PETG"), None)],
            Some(5.0)
        )),
        [(None, 5)]
    );
    assert_eq!(needs(&plate(&[(None, Some(2.0))], None)), [(None, 2)]);
    // Up, never to the nearest: 4.1 g needs 5.
    assert_eq!(
        needs(&plate(&[(Some("PETG"), Some(4.1))], None)),
        [(Some("PETG".into()), 5)]
    );
    // Nothing said, or nothing used.
    assert!(needs(&plate(&[(Some("PLA"), None)], None)).is_empty());
    assert!(needs(&plate(&[(Some("PLA"), Some(0.0))], Some(0.0))).is_empty());
}

#[test]
fn the_check_compares_each_material_with_the_shelf() {
    use pop_server::checks::{Outcome, filament};
    let stock = |colors: &[(&str, i64)]| pop_server::api::FilamentStock {
        live: true,
        colors: colors
            .iter()
            .map(|(m, g)| pop_server::api::StockColor {
                material: Some((*m).into()),
                color: Some("Any".into()),
                swatch: None,
                grams: *g,
                spools: 1,
                running_low: false,
                bought: None,
            })
            .collect(),
    };
    let shelf = stock(&[("PLA", 1500), ("pla", 640), ("PETG", 90)]);
    let words = |o: Outcome| match o {
        Outcome::Pass(w) => (true, w),
        Outcome::Fail(w) => (false, w),
    };
    assert_eq!(
        words(filament(
            Some(&shelf),
            &plate(&[(Some("PLA"), Some(212.0))], None)
        )),
        (true, "the shelf has 2.1 kg of PLA.".into())
    );
    assert_eq!(
        words(filament(
            Some(&shelf),
            &plate(
                &[(Some("PLA"), Some(12.0)), (Some("PETG"), Some(140.0))],
                None
            )
        )),
        (
            false,
            "the print needs about 140 g of PETG, and the shelf has 90 g.".into()
        )
    );
    // A material the shelf has none of.
    assert_eq!(
        words(filament(
            Some(&shelf),
            &plate(&[(Some("ASA"), Some(5.0))], None)
        )),
        (
            false,
            "the print needs about 5 g of ASA, and the shelf has 0 g.".into()
        )
    );
    // A file that doesn't say which material: everything on the shelf.
    assert!(
        words(filament(
            Some(&shelf),
            &plate(&[(None, Some(2200.0))], None)
        ))
        .0
    );
    // Exactly what the shelf has is enough.
    assert!(
        words(filament(
            Some(&shelf),
            &plate(&[(None, Some(2230.0))], None)
        ))
        .0
    );
    assert!(
        !words(filament(
            Some(&shelf),
            &plate(&[(None, Some(2231.0))], None)
        ))
        .0
    );
    // Nothing to compare: passes, saying why.
    assert_eq!(
        words(filament(Some(&shelf), &plate(&[(Some("PLA"), None)], None))),
        (
            true,
            "the file doesn't say how much filament it uses.".into()
        )
    );
    assert_eq!(
        words(filament(None, &plate(&[(Some("PLA"), Some(5.0))], None))),
        (true, "POP doesn't read the filament from BAM!.".into())
    );
}

#[test]
fn weights_read_as_the_shelf_shows_them() {
    use pop_server::checks::weight;
    assert_eq!(weight(0), "0 g");
    assert_eq!(weight(999), "999 g");
    assert_eq!(weight(1000), "1 kg");
    assert_eq!(weight(1949), "1.9 kg");
    assert_eq!(weight(1950), "2 kg");
    assert_eq!(weight(2149), "2.1 kg");
    assert_eq!(weight(12_000), "12 kg");
}

// ---- weighing a spool back in (#79) ---------------------------------------------

async fn post(
    app: &Router,
    uri: &str,
    from: &str,
    cookie: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let mut req = req.body(Body::from(body.to_string())).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
    let res = app.clone().oneshot(req).await.unwrap();
    let code = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

impl Pop {
    async fn weigh(
        &self,
        spool: &str,
        from: &str,
        cookie: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let uri = format!("/api/filament/{}/weigh", self.fake.id(spool));
        post(&self.app, &uri, from, cookie, body).await
    }

    async fn audit(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'spool_weighed' ORDER BY id")
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_spool_weighed_back_in_tells_bam_and_is_recorded() {
    let pop = pop().await;
    pop.until("its spools", |f| f.spools.len() == 5).await;
    let coral = pop.fake.id("coral").to_owned();
    // On the Voron, as the last print there said (#78).
    sqlx::query(
        "INSERT INTO printer_spools (printer, spool, at) VALUES ('voron', ?, 1), ('mk4', 'another', 1)",
    )
    .bind(&coral)
    .execute(&pop.db)
    .await
    .unwrap();

    let (code, body) = pop
        .weigh(
            "coral",
            LOCAL,
            Some(&pop.member),
            serde_json::json!({ "grams": 655 }),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["grams"], 655);
    assert_eq!(body["id"], coral.as_str());
    assert_eq!(pop.fake.stock(&coral), Some(655));
    assert!(
        pop.fake
            .requests()
            .contains(&format!("POST /api/v1/assets/{coral}/quantity")),
        "{:?}",
        pop.fake.requests()
    );
    assert_eq!(
        pop.audit().await,
        ["Grace weighed \"PLA Coral\" back in: 655 g (was 680 g)"]
    );
    // Back on the shelf: on no printer, and only it.
    let on: Vec<(String, String)> = sqlx::query_as("SELECT printer, spool FROM printer_spools")
        .fetch_all(&pop.db)
        .await
        .unwrap();
    assert_eq!(on, [("mk4".to_owned(), "another".to_owned())]);
    // And the shelf follows, live.
    pop.until("Coral at 655 g", |f| {
        f.spools.iter().any(|s| s.id == coral && s.grams == 655)
    })
    .await;
}

#[tokio::test]
async fn a_spool_weighed_on_its_reel_has_the_empty_spool_taken_off() {
    let pop = pop().await;
    pop.until("its spools", |f| f.spools.len() == 5).await;
    let coral = pop.fake.id("coral").to_owned();
    let weigh = |grams: i64| serde_json::json!({ "grams": grams, "with_spool": true });

    // BAM! doesn't say what it weighs empty: POP won't guess.
    let (code, body) = pop
        .weigh("coral", LOCAL, Some(&pop.member), weigh(905))
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("weighs empty"),
        "{body}"
    );
    assert_eq!(pop.fake.stock(&coral), Some(680));

    pop.fake.edit(&coral, "tare", " 250 g ");
    pop.until("Coral's empty weight", |f| {
        f.spools
            .iter()
            .any(|s| s.id == coral && s.tare == Some(250))
    })
    .await;
    let (code, body) = pop
        .weigh("coral", LOCAL, Some(&pop.member), weigh(905))
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(pop.fake.stock(&coral), Some(655));
    // Exactly the reel: empty.
    let (code, _) = pop
        .weigh("coral", LOCAL, Some(&pop.member), weigh(250))
        .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(pop.fake.stock(&coral), Some(0));
    // Less than the reel is a misreading.
    let (code, body) = pop
        .weigh("coral", LOCAL, Some(&pop.member), weigh(249))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        body["error"],
        "That's less than the empty spool weighs (250 g)."
    );
    assert_eq!(pop.fake.stock(&coral), Some(0));
}

#[tokio::test]
async fn a_weight_no_scale_says_is_refused_and_nothing_changes() {
    let pop = pop().await;
    pop.until("its spools", |f| f.spools.len() == 5).await;
    let coral = pop.fake.id("coral").to_owned();
    for body in [
        serde_json::json!({ "grams": -1 }),
        serde_json::json!({ "grams": 100_001 }),
        serde_json::json!({ "grams": "655" }),
        serde_json::json!({}),
    ] {
        let (code, said) = pop
            .weigh("coral", LOCAL, Some(&pop.member), body.clone())
            .await;
        assert!(code.is_client_error(), "{body}: {code} {said}");
    }
    assert_eq!(pop.fake.stock(&coral), Some(680));
    // The most a scale is taken to say is taken.
    let (code, _) = pop
        .weigh(
            "coral",
            LOCAL,
            Some(&pop.member),
            serde_json::json!({ "grams": 100_000 }),
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(pop.fake.stock(&coral), Some(100_000));
    // Something on the shelf that isn't a spool, or no spool at all.
    let (code, _) = pop
        .weigh(
            "holder",
            LOCAL,
            Some(&pop.member),
            serde_json::json!({ "grams": 5 }),
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let (code, _) = post(
        &pop.app,
        "/api/filament/nothing-here/weigh",
        LOCAL,
        Some(&pop.member),
        serde_json::json!({ "grams": 5 }),
    )
    .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(pop.audit().await.len(), 1);
}

#[tokio::test]
async fn only_a_member_at_the_space_or_an_admin_weighs_a_spool() {
    let pop = pop().await;
    pop.until("its spools", |f| f.spools.len() == 5).await;
    let coral = pop.fake.id("coral").to_owned();
    let body = serde_json::json!({ "grams": 1 });
    // At the space, signed out; a member online; a stranger online.
    for (from, cookie) in [
        (LOCAL, None),
        (ONLINE, Some(pop.member.as_str())),
        (ONLINE, None),
    ] {
        let (code, said) = pop.weigh("coral", from, cookie, body.clone()).await;
        assert!(
            code == StatusCode::UNAUTHORIZED || code == StatusCode::FORBIDDEN,
            "{from} {cookie:?}: {code} {said}"
        );
    }
    assert_eq!(pop.fake.stock(&coral), Some(680));
    assert!(pop.audit().await.is_empty());
    assert!(
        !pop.fake.requests().iter().any(|r| r.ends_with("/quantity")),
        "BAM! was asked: {:?}",
        pop.fake.requests()
    );
}

#[tokio::test]
async fn a_weight_bam_refuses_is_said_and_not_recorded() {
    let pop = pop().await;
    pop.until("its spools", |f| f.spools.len() == 5).await;
    let coral = pop.fake.id("coral").to_owned();
    pop.fake.forbid_stock(true);
    let (code, body) = pop
        .weigh(
            "coral",
            LOCAL,
            Some(&pop.member),
            serde_json::json!({ "grams": 655 }),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_GATEWAY, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("stock.record"),
        "{body}"
    );
    assert_eq!(pop.fake.stock(&coral), Some(680));
    assert!(pop.audit().await.is_empty());
}

#[test]
fn an_empty_spools_weight_is_whole_grams_or_nothing() {
    use pop_integrations::bam::{Asset, AssetCore, Stock};
    let tare = |v: &str| {
        let a = Asset {
            asset: AssetCore {
                id: "a1".into(),
                name: "Spool".into(),
                updated_at: "2026-12-02T00:00:00Z".into(),
                archived_at: None,
                stock: Some(Stock {
                    quantity: 300,
                    unit: "g".into(),
                    low_stock_threshold: None,
                    is_running_low: false,
                }),
            },
            categories: vec![],
            field_values: [("tare".to_owned(), v.to_owned())].into(),
            effective_fields: vec![],
        };
        pop_server::filament::spool(&a, &FilamentFields::default())
            .unwrap()
            .tare
    };
    for (v, want) in [
        ("250", Some(250)),
        ("250 g", Some(250)),
        ("250g", Some(250)),
        (" 0 ", Some(0)),
        ("10000", Some(10_000)),
        ("10001", None),
        ("-5", None),
        ("250.5", None),
        ("a quarter kilo", None),
        ("", None),
    ] {
        assert_eq!(tare(v), want, "{v:?}");
    }
}

// ---- adding a spool to BAM! (#259) ------------------------------------------------

const ADD: &str = include_str!("../../pop-integrations/tests/recordings/v0.20.1/add_spool.json");

impl Pop {
    /// Let POP's token add to the filament tree, the material required, as
    /// the add recording's BAM! had it.
    fn let_add(&self) {
        let tree: Vec<&str> = ["filament", "pla", "petg", "silk"]
            .iter()
            .map(|n| self.fake.id(n))
            .collect();
        self.fake.let_add(ADD, &tree, &["material"]);
    }

    async fn add(&self, from: &str, cookie: Option<&str>, body: Value) -> (StatusCode, Value) {
        post(&self.app, "/api/admin/filament/spools", from, cookie, body).await
    }

    fn asked_to_add(&self) -> bool {
        self.fake
            .requests()
            .iter()
            .any(|r| r == "POST /api/v1/assets")
    }
}

#[tokio::test]
async fn an_admin_adds_a_spool_that_came_without_a_request() {
    let pop = pop_adding(true).await;
    pop.let_add();
    let f = pop.until("its spools", |f| f.spools.len() == 5).await;
    assert!(f.adding);
    let body = serde_json::json!({"material": "ASA", "color": "White",
        "spool": {"name": "ASA White", "bought": "space", "grams": 750}});
    let (code, s) = pop.add(ONLINE, Some(&pop.admin), body).await;
    assert_eq!(code, StatusCode::CREATED, "{s}");
    let s: Spool = serde_json::from_value(s).unwrap();
    assert_eq!(
        (
            s.name.as_str(),
            s.material.as_deref(),
            s.color.as_deref(),
            s.bought,
            s.grams
        ),
        (
            "ASA White",
            Some("ASA"),
            Some("White"),
            Some(Bought::Space),
            750
        )
    );
    // There's no ASA subcategory, so it is in the filament category itself;
    // and the shelf has it, as BAM! said.
    let bam = Bam::new(pop.fake.url(), TOKEN).unwrap();
    let top = bam.assets(pop.fake.id("filament"), false).await.unwrap();
    assert!(top.iter().any(|a| a.asset.id == s.id));
    pop.until("the new spool", |f| f.spools.iter().any(|x| x.id == s.id))
        .await;
    // A material with its own subcategory goes in it.
    let body = serde_json::json!({"material": "PETG", "color": "Red",
        "spool": {"name": "PETG Red", "grams": 1000}});
    let (code, r) = pop.add(ONLINE, Some(&pop.admin), body).await;
    assert_eq!(code, StatusCode::CREATED, "{r}");
    let petg = bam.assets(pop.fake.id("petg"), false).await.unwrap();
    assert!(petg.iter().any(|a| a.asset.id == r["id"]), "{r}");
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'spool_added' ORDER BY id")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert_eq!(
        audit,
        [
            "Ada added \"ASA White\" to BAM!, 750 g of White ASA",
            "Ada added \"PETG Red\" to BAM!, 1000 g of Red PETG",
        ]
    );
}

#[tokio::test]
async fn only_an_admin_adds_a_spool_and_only_when_pop_may() {
    let pop = pop_adding(true).await;
    pop.let_add();
    let body = serde_json::json!({"material": "PLA", "color": "Teal",
        "spool": {"name": "PLA Teal 1", "grams": 1000}});
    for (from, cookie) in [
        (LOCAL, None),
        (LOCAL, Some(pop.member.as_str())),
        (ONLINE, None),
    ] {
        let (code, said) = pop.add(from, cookie, body.clone()).await;
        assert!(
            code == StatusCode::UNAUTHORIZED || code == StatusCode::FORBIDDEN,
            "{from} {cookie:?}: {code} {said}"
        );
    }
    assert!(!pop.asked_to_add());
    // Off: the shelf says so, and an add says how to turn it on.
    let off = pop_adding(false).await;
    off.let_add();
    let f = off.until("its spools", |f| f.spools.len() == 5).await;
    assert!(!f.adding);
    let (code, said) = off.add(ONLINE, Some(&off.admin), body.clone()).await;
    assert_eq!(code, StatusCode::CONFLICT, "{said}");
    assert!(
        said["error"].as_str().unwrap().contains("add_spools"),
        "{said}"
    );
    assert!(!off.asked_to_add());
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'spool_added'")
            .fetch_all(&off.db)
            .await
            .unwrap();
    assert!(audit.is_empty());
}

#[tokio::test]
async fn a_spool_bam_refuses_is_said_and_not_recorded() {
    let pop = pop_adding(true).await;
    // POP's token without assets.write.
    let body = serde_json::json!({"material": "PLA", "color": "Teal",
        "spool": {"name": "PLA Teal 1", "grams": 1000}});
    let (code, said) = pop.add(ONLINE, Some(&pop.admin), body).await;
    assert_eq!(code, StatusCode::BAD_GATEWAY, "{said}");
    assert!(
        said["error"].as_str().unwrap().contains("assets.write"),
        "{said}"
    );
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'spool_added'")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert!(audit.is_empty());
}

/// Where a new spool goes, by the rule docs/integrations/bam.md states:
/// the filament category's own subcategory named for its material, matched
/// without regard to case, or the filament category itself.
#[test]
fn a_new_spool_goes_in_its_materials_own_subcategory() {
    use pop_integrations::bam::Category;
    let cat = |id: &str, name: &str, parent: Option<&str>| Category {
        id: id.into(),
        name: name.into(),
        parent_id: parent.map(Into::into),
    };
    let tree = [
        cat("root", "Filament", None),
        cat("pla", "PLA", Some("root")),
        cat("silk", "Silk", Some("pla")),
        // Named for a material, but not the filament category's own.
        cat("petg-elsewhere", "PETG", Some("pla")),
        cat("tools", "ASA", None),
    ];
    let to = |m: &str| pop_server::filament::category_for("root", m, &tree);
    assert_eq!(to("PLA"), "pla");
    assert_eq!(to(" pla "), "pla");
    assert_eq!(to("PETG"), "root");
    assert_eq!(to("ASA"), "root");
    assert_eq!(to("Silk"), "root");
}
