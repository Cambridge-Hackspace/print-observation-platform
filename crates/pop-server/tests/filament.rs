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
    fake: FakeBam,
    view: tokio::sync::watch::Receiver<pop_integrations::sync::View>,
    member: String,
    _dir: tempfile::TempDir,
}

async fn pop() -> Pop {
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
    let state = AppState::new(db, Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_filament(FilamentSource {
            view: view.clone(),
            fields: FilamentFields::default(),
        });
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        std::time::Instant::now(),
    );
    Pop {
        app: router(state),
        fake,
        view,
        member,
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
