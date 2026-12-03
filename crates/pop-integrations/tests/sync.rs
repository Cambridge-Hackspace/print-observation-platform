//! Keeping printers in sync with BAM! (#22), against a fake BAM! built from a
//! real one's recorded answers and live frames.

use std::time::Duration;

use pop_integrations::{
    bam::Bam,
    fakes::bam::{FakeBam, TOKEN},
    sync::{self, Options, View},
};
use serde_json::json;
use tokio::sync::watch;

const RECORDING: &str = include_str!("recordings/v0.20.0/recordings.json");

fn quick(backstop: Duration) -> Options {
    Options {
        backstop,
        first_retry: Duration::from_millis(50),
        max_retry: Duration::from_millis(200),
        hello_within: Duration::from_secs(2),
    }
}

async fn until(rx: &watch::Receiver<View>, what: &str, ok: impl Fn(&View) -> bool) -> View {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    loop {
        let v = rx.borrow().clone();
        if ok(&v) {
            return v;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never {what}: {v:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn field(v: &View, name: &str, key: &str) -> Option<String> {
    v.assets
        .iter()
        .find(|a| a.asset.name == name)?
        .field_values
        .get(key)
        .cloned()
}

async fn running(
    backstop: Duration,
) -> (FakeBam, watch::Receiver<View>, tokio::task::JoinHandle<()>) {
    let fake = FakeBam::start(RECORDING).await;
    let (rx, task) = sync::spawn(
        Bam::new(fake.url(), TOKEN).unwrap(),
        fake.id("printers").to_owned(),
        quick(backstop),
    );
    until(&rx, "read once, live", |v| v.live && v.reads >= 1).await;
    (fake, rx, task)
}

/// The issue's "done when": a printer edited while POP is disconnected is
/// picked up when POP reconnects.
#[tokio::test]
async fn an_edit_made_while_disconnected_is_picked_up_on_reconnect() {
    let (fake, rx, _t) = running(Duration::from_secs(3600)).await;
    let voron = fake.id("voron").to_owned();
    let before = field(&rx.borrow(), "Voron 2.4", "address").unwrap();

    fake.refuse_live(true);
    fake.drop_live();
    until(&rx, "disconnected", |v| !v.live).await;
    fake.edit(&voron, "address", "ws://voron-new.local:7125/websocket");
    tokio::time::sleep(Duration::from_millis(400)).await;
    // Disconnected, the edit's event went nowhere: POP still has the old one.
    assert_eq!(field(&rx.borrow(), "Voron 2.4", "address").unwrap(), before);
    let reads_while_away = fake.category_reads();
    let opened_before = fake.live_opened();

    fake.refuse_live(false);
    let v = until(&rx, "the edit, after reconnecting", |v| {
        field(v, "Voron 2.4", "address").as_deref() == Some("ws://voron-new.local:7125/websocket")
    })
    .await;
    assert!(v.live);
    // Picked up by reading again on reconnecting: a new connection, and a
    // read after it.
    assert!(fake.live_opened() > opened_before);
    assert!(fake.category_reads() > reads_while_away);
}

#[tokio::test]
async fn an_edit_made_while_connected_arrives_by_its_event() {
    let (fake, rx, _t) = running(Duration::from_secs(3600)).await;
    let mk4 = fake.id("mk4").to_owned();
    let reads = rx.borrow().reads;
    fake.edit(&mk4, "address", "http://192.168.1.99");
    let v = until(&rx, "the MK4's new address", |v| {
        field(v, "MK4", "address").as_deref() == Some("http://192.168.1.99")
    })
    .await;
    assert!(v.reads > reads);
}

#[tokio::test]
async fn an_archived_printer_moves_to_the_archived_and_back_when_restored() {
    let (fake, rx, _t) = running(Duration::from_secs(3600)).await;
    let x1 = fake.id("x1").to_owned();
    fake.archive(&x1);
    until(&rx, "the X1 archived", |v| {
        !v.assets.iter().any(|a| a.asset.id == x1) && v.archived.iter().any(|a| a.asset.id == x1)
    })
    .await;
    fake.restore(&x1);
    until(&rx, "the X1 back", |v| {
        v.assets.iter().any(|a| a.asset.id == x1)
    })
    .await;
}

#[tokio::test]
async fn a_new_printer_appears() {
    let (fake, rx, _t) = running(Duration::from_secs(3600)).await;
    let id = fake.add(
        fake.id("mk4"),
        "MK4 number two",
        json!({"connection": "prusalink", "address": "http://192.168.1.70"}),
    );
    until(&rx, "the new printer", |v| {
        v.assets.iter().any(|a| a.asset.id == id)
    })
    .await;
}

#[tokio::test]
async fn the_backstop_catches_a_change_whose_event_never_came() {
    let (fake, rx, _t) = running(Duration::from_millis(200)).await;
    fake.edit_without_event(fake.id("mk4"), "model", "MK4S");
    until(&rx, "the change, by the backstop", |v| {
        field(v, "MK4", "model").as_deref() == Some("MK4S")
    })
    .await;
}

#[tokio::test]
async fn without_a_backstop_a_change_with_no_event_is_not_seen() {
    // The control for the test above: it is the backstop that caught it.
    let (fake, rx, _t) = running(Duration::from_secs(3600)).await;
    fake.edit_without_event(fake.id("mk4"), "model", "MK4S");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        field(&rx.borrow(), "MK4", "model").as_deref(),
        Some("Original Prusa MK4")
    );
}

#[tokio::test]
async fn a_bad_token_is_said_and_nothing_is_read() {
    let fake = FakeBam::start(RECORDING).await;
    let (rx, _t) = sync::spawn(
        Bam::new(fake.url(), "bam_wrong").unwrap(),
        fake.id("printers").to_owned(),
        quick(Duration::from_secs(3600)),
    );
    let v = until(&rx, "the refusal", |v| v.error.is_some()).await;
    assert!(!v.live && v.reads == 0);
    assert!(v.error.unwrap().contains("token"));
}

// ---- the filament (#76): a category and its subcategories ------------------

const FILAMENT: &str = include_str!("recordings/v0.20.1/filament.json");

fn names(list: &[pop_integrations::bam::Asset]) -> Vec<String> {
    let mut n: Vec<String> = list.iter().map(|a| a.asset.name.clone()).collect();
    n.sort();
    n
}

#[tokio::test]
async fn the_filament_is_read_from_its_category_and_every_subcategory() {
    let fake = FakeBam::start(FILAMENT).await;
    let (rx, _task) = sync::spawn_watch(
        Bam::new(fake.url(), TOKEN).unwrap(),
        sync::Watch::filament(fake.id("filament")),
        quick(Duration::from_secs(300)),
    );
    let v = until(&rx, "read once, live", |v| v.live && v.reads >= 1).await;
    // BAM!'s list of the category itself holds only its own three; the PLA
    // subcategory's three spools, its Silk subcategory's one, and PETG's
    // archived one come from theirs.
    assert_eq!(
        names(&v.assets),
        [
            "PETG Blue",
            "PLA Black 1",
            "PLA Black 2",
            "PLA Coral",
            "PLA Silk Gold",
            "Spool holder",
            "TPU Red"
        ]
    );
    assert_eq!(names(&v.archived), ["PETG White"]);
    let coral = v
        .assets
        .iter()
        .find(|a| a.asset.name == "PLA Coral")
        .unwrap();
    let stock = coral.asset.stock.as_ref().unwrap();
    assert_eq!((stock.quantity, stock.unit.as_str()), (680, "g"));
    let holder = v
        .assets
        .iter()
        .find(|a| a.asset.name == "Spool holder")
        .unwrap();
    assert_eq!(holder.asset.stock, None);

    // The fake lists a category's own, as BAM! does: were it to list every
    // asset under every category, the tree would be read whatever POP did.
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    assert_eq!(
        names(&bam.assets(fake.id("pla"), false).await.unwrap()),
        ["PLA Black 1", "PLA Black 2", "PLA Coral"]
    );
    assert_eq!(
        names(&bam.assets(fake.id("filament"), false).await.unwrap()),
        ["PETG Blue", "Spool holder", "TPU Red"]
    );

    // A spool in two subcategories is one spool.
    let coral = fake.id("coral").to_owned();
    fake.recategorize(&coral, &[fake.id("pla"), fake.id("petg")]);
    let v = until(&rx, "Coral in two", |v| {
        v.assets
            .iter()
            .any(|a| a.asset.id == coral && a.categories.len() == 2)
    })
    .await;
    assert_eq!(
        v.assets.iter().filter(|a| a.asset.id == coral).count(),
        1,
        "{:?}",
        names(&v.assets)
    );

    // A use in BAM! is followed live, by its own kind of event.
    fake.set_stock(&coral, 99);
    until(&rx, "Coral at 99 g", |v| {
        v.assets.iter().any(|a| {
            a.asset.id == coral && a.asset.stock.as_ref().is_some_and(|s| s.quantity == 99)
        })
    })
    .await;
    assert!(
        fake.requests().iter().any(|r| r.contains("events/live")
            && r.contains("asset.quantity_changed")
            && r.contains("asset.running_low")
            && r.contains("asset.restocked")),
        "{:?}",
        fake.requests()
    );
}

#[tokio::test]
async fn the_printers_are_still_the_category_alone() {
    // The printer recording has a Resin printers subcategory holding Form 3:
    // not a printer POP reads, since the printers are not a tree.
    let (fake, rx, _task) = running(Duration::from_secs(300)).await;
    let v = rx.borrow().clone();
    assert!(
        !v.assets.iter().any(|a| a.asset.name == "Form 3"),
        "{:?}",
        names(&v.assets)
    );
    // Never even asked for: Form 3 is not in the fake's state, so its
    // absence alone would prove nothing.
    let resin = fake.id("resin");
    assert!(
        !fake
            .requests()
            .iter()
            .any(|r| r.starts_with("GET /api/v1/assets?") && r.contains(resin)),
        "{:?}",
        fake.requests()
    );
    assert_eq!(v.error, None);
}

#[tokio::test]
async fn one_fake_bam_serves_the_printers_and_the_filament_together() {
    // As a space's one BAM! does, and as the end-to-end battery runs it.
    let fake = FakeBam::start_all(&[("", RECORDING), ("filament.", FILAMENT)]).await;
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    let mut categories: Vec<String> = bam
        .categories()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    categories.sort();
    let mut both = vec![
        fake.id("printers").to_owned(),
        fake.id("resin").to_owned(),
        fake.id("filament").to_owned(),
        fake.id("filament.filament").to_owned(),
        fake.id("filament.pla").to_owned(),
        fake.id("filament.petg").to_owned(),
        fake.id("filament.silk").to_owned(),
    ];
    both.sort();
    assert_eq!(categories, both);

    let (printers, _p) = sync::spawn(
        Bam::new(fake.url(), TOKEN).unwrap(),
        fake.id("printers").to_owned(),
        quick(Duration::from_secs(300)),
    );
    let (filament, _f) = sync::spawn_watch(
        Bam::new(fake.url(), TOKEN).unwrap(),
        sync::Watch::filament(fake.id("filament.filament")),
        quick(Duration::from_secs(300)),
    );
    let p = until(&printers, "the printers", |v| v.live && v.reads >= 1).await;
    let f = until(&filament, "the filament", |v| v.live && v.reads >= 1).await;
    assert!(p.assets.iter().any(|a| a.asset.name == "Voron 2.4"));
    assert!(!p.assets.iter().any(|a| a.asset.name.starts_with("PLA")));
    assert_eq!(names(&f.assets).len(), 7, "{:?}", names(&f.assets));
    assert_eq!(f.error, None);
}
