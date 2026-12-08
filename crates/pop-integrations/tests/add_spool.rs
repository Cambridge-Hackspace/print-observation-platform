//! Adding a spool of filament (#259): POP's BAM! client against the fake,
//! and the fake against what a real BAM! v0.20.1 answered
//! (recordings/v0.20.1/add_spool.json, by tools/bam/record_add_spool.py).

use std::collections::BTreeMap;

use pop_integrations::{
    bam::{Bam, BamError, NewAsset, NewStock},
    fakes::bam::{FakeBam, TOKEN},
};
use serde_json::{Value, json};

const FILAMENT: &str = include_str!("recordings/v0.20.1/filament.json");
const ADD: &str = include_str!("recordings/v0.20.1/add_spool.json");

fn recorded() -> Value {
    serde_json::from_str::<Value>(ADD).unwrap()["recorded"].clone()
}

/// What BAM! answered, read from the recording itself rather than from the
/// fake that serves it: what POP's handling is built on.
#[test]
fn the_recording_shows_what_pop_relies_on() {
    let r = recorded();
    let made = &r["add"];
    assert_eq!(made["status"], 201);
    let asset = &made["body"]["asset"];
    assert_eq!(asset["asset"]["name"], "PLA Teal 1");
    assert_eq!(
        asset["asset"]["stock"],
        json!({"quantity": 1000, "unit": "g", "low_stock_threshold": null, "is_running_low": false})
    );
    assert_eq!(asset["field_values"]["material"], "PLA");
    assert_eq!(asset["field_values"]["tare"], "250");
    assert_eq!(asset["categories"][0]["name"], "PLA");
    // Without assets.write at all, and with it outside the category's scope:
    // both 403, told apart only by BAM!'s words.
    assert_eq!(r["add_without_permission"]["status"], 403);
    assert_eq!(
        r["add_without_permission"]["body"]["error"],
        "Forbidden: insufficient permissions"
    );
    assert_eq!(r["add_outside_scope"]["status"], 403);
    assert_eq!(
        r["add_outside_scope"]["body"]["error"],
        "Forbidden: you cannot put assets in default"
    );
    assert_eq!(r["add_without_material"]["status"], 400);
    assert_eq!(
        r["add_without_material"]["body"]["error"],
        "required field \"Material\" (material) is missing"
    );
    // The new spool is listed in its category, and its creation and its
    // stock are two events, in that order.
    assert_eq!(
        r["pla_assets"]["body"]["assets"][0]["asset"]["id"],
        asset["asset"]["id"]
    );
    let kinds: Vec<&str> = r["events"]["body"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["asset.created", "asset.quantity_changed"]);
}

/// A fake on the filament recording, letting POP add to its filament tree
/// with the material required, as the add recording's BAM! did.
async fn fake() -> FakeBam {
    let fake = FakeBam::start(FILAMENT).await;
    let tree: Vec<&str> = ["filament", "pla", "petg", "silk"]
        .iter()
        .map(|n| fake.id(n))
        .collect();
    fake.let_add(ADD, &tree, &["material"]);
    fake
}

/// The fake adds as the real BAM! did: every add the recording holds with
/// POP's token, asked of the fake with its own category ids for the
/// recording's, gets the recorded status and words, or the asset as made.
#[tokio::test]
async fn the_fake_adds_as_the_real_bam_did() {
    let rec: Value = serde_json::from_str(ADD).unwrap();
    let fake = fake().await;
    let ours = |id: &Value| -> Value {
        if id == &rec["ids"]["pla"] {
            json!(fake.id("pla"))
        } else {
            // Tools: in no scope POP's token may write in, here as there.
            id.clone()
        }
    };
    let mut checked = 0;
    for (name, r) in rec["recorded"].as_object().unwrap() {
        // Another token's request is the fake without let_add, below.
        if r["method"] != "POST" || name == "add_without_permission" {
            continue;
        }
        let mut body = r["request"].clone();
        let cats: Vec<Value> = body["category_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(ours)
            .collect();
        body["category_ids"] = json!(cats);
        let res = reqwest::Client::new()
            .post(format!("{}/api/v1/assets", fake.url()))
            .bearer_auth(TOKEN)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        let got: Value = res.json().await.unwrap();
        assert_eq!(
            status as u64,
            r["status"].as_u64().unwrap(),
            "{name}: {got}"
        );
        if status == 201 {
            let (a, want) = (&got["asset"], &r["body"]["asset"]);
            assert_eq!(a["asset"]["name"], want["asset"]["name"], "{name}");
            assert_eq!(a["asset"]["stock"], want["asset"]["stock"], "{name}");
            assert_eq!(a["field_values"], want["field_values"], "{name}");
            assert_eq!(a["categories"][0]["id"], fake.id("pla"), "{name}");
            assert_eq!(a["categories"][0]["name"], "PLA", "{name}");
        } else {
            assert_eq!(got["error"], r["body"]["error"], "{name}");
        }
        checked += 1;
    }
    // add, add_without_material, add_outside_scope.
    assert_eq!(checked, 3);
}

fn teal(category: &str) -> NewAsset {
    NewAsset {
        name: "PLA Teal 1".into(),
        category_ids: vec![category.into()],
        field_values: BTreeMap::from([
            ("material".into(), "PLA".into()),
            ("color".into(), "Teal".into()),
        ]),
        stock: Some(NewStock {
            quantity: 1000,
            unit: "g".into(),
            low_stock_threshold: None,
        }),
    }
}

/// What POP sends is what the recorder sent a real BAM!: the same keys, an
/// absent threshold as `null`.
#[test]
fn pop_asks_as_the_recorder_did() {
    let sent = serde_json::to_value(teal("c")).unwrap();
    let r = recorded();
    let want = &r["add"]["request"];
    let keys = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(keys(&sent), keys(want));
    assert_eq!(sent["stock"], want["stock"]);
}

#[tokio::test]
async fn a_spool_is_added_and_listed() {
    let fake = fake().await;
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    let a = bam.add(&teal(fake.id("pla"))).await.unwrap();
    assert_eq!(a.asset.name, "PLA Teal 1");
    assert_eq!(a.asset.stock.as_ref().unwrap().quantity, 1000);
    assert_eq!(a.field_values["color"], "Teal");
    let listed = bam.assets(fake.id("pla"), false).await.unwrap();
    assert!(listed.iter().any(|l| l.asset.id == a.asset.id));
}

#[tokio::test]
async fn a_token_without_assets_write_is_told_what_its_role_needs() {
    let fake = FakeBam::start(FILAMENT).await;
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    let e = bam.add(&teal(fake.id("pla"))).await.unwrap_err();
    assert!(matches!(e, BamError::Permission(_)), "{e:?}");
    assert!(e.to_string().contains("assets.write"), "{e}");
}

#[tokio::test]
async fn a_category_outside_the_scope_is_refused() {
    let fake = fake().await;
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    let e = bam.add(&teal("somewhere-else")).await.unwrap_err();
    assert!(
        matches!(e, BamError::Permission(ref m) if m.contains("cannot put assets in")),
        "{e:?}"
    );
}

#[tokio::test]
async fn a_spool_without_its_material_is_refused_in_bams_words() {
    let fake = fake().await;
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    let mut a = teal(fake.id("pla"));
    a.field_values.remove("material");
    let e = bam.add(&a).await.unwrap_err();
    assert!(
        matches!(e, BamError::Unexpected(ref m) if m.contains("required field \"Material\" (material) is missing")),
        "{e:?}"
    );
}
