//! Using filament (#78) and weighing it (#79): POP's BAM! client against the
//! fake, and the fake against what a real BAM! v0.20.1 answered.

use pop_integrations::{
    bam::{Bam, BamError},
    fakes::bam::{FakeBam, TOKEN},
};
use serde_json::Value;

const FILAMENT: &str = include_str!("recordings/v0.20.1/filament.json");

/// The fake makes a stock change as the real BAM! did: every quantity
/// request the recording holds, asked of a fresh fake (whose spools are as
/// the recording listed them, before the change), is answered with the
/// recorded status, the recorded error, or an asset at the recorded weight.
#[tokio::test]
async fn the_fake_changes_stock_as_the_real_bam_did() {
    let rec: Value = serde_json::from_str(FILAMENT).unwrap();
    let mut checked = 0;
    for (name, r) in rec["recorded"].as_object().unwrap() {
        let path = r["path"].as_str().unwrap();
        // Another token's request is the fake's forbid_stock, below.
        if r["method"] != "POST" || !path.ends_with("/quantity") || name == "use_without_permission"
        {
            continue;
        }
        let fake = FakeBam::start(FILAMENT).await;
        let res = reqwest::Client::new()
            .post(format!("{}{path}", fake.url()))
            .bearer_auth(TOKEN)
            .json(&r["request"])
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        let body: Value = res.json().await.unwrap();
        assert_eq!(
            status as u64,
            r["status"].as_u64().unwrap(),
            "{name}: {body}"
        );
        if status == 200 {
            assert_eq!(
                body["asset"]["asset"]["stock"]["quantity"],
                r["body"]["asset"]["asset"]["stock"]["quantity"],
                "{name}"
            );
        } else {
            assert_eq!(body["error"], r["body"]["error"], "{name}");
        }
        checked += 1;
    }
    // use, use_too_much, weigh, neither, not_counted.
    assert_eq!(checked, 5);
}

#[tokio::test]
async fn a_spool_is_used_given_back_and_weighed() {
    let fake = FakeBam::start(FILAMENT).await;
    let bam = Bam::new(fake.url(), TOKEN).unwrap();
    let coral = fake.id("coral").to_owned();
    assert_eq!(fake.stock(&coral), Some(680));

    let a = bam.use_up(&coral, 43).await.unwrap();
    assert_eq!(a.asset.stock.unwrap().quantity, 637);
    assert_eq!(fake.stock(&coral), Some(637));

    // More than there is changes nothing, and says what is left.
    let e = bam.use_up(&coral, 5000).await.unwrap_err();
    assert!(matches!(e, BamError::NotEnough(_)), "{e:?}");
    assert_eq!(e.left(), Some(637));
    assert_eq!(fake.stock(&coral), Some(637));

    bam.give_back(&coral, 43).await.unwrap();
    assert_eq!(fake.stock(&coral), Some(680));
    let a = bam.set_quantity(&coral, 655).await.unwrap();
    assert_eq!(a.asset.stock.unwrap().quantity, 655);

    // Something not counted by quantity is not a spool to use.
    let holder = fake.id("holder").to_owned();
    let e = bam.use_up(&holder, 1).await.unwrap_err();
    assert!(
        matches!(e, BamError::Unexpected(ref m) if m.contains("not counted by quantity")),
        "{e:?}"
    );
    assert_eq!(e.left(), None);

    // Both at once, as BAM! refuses them (handleAdjustQuantity: "Give
    // either adjust or set"): never recorded, so asked of the fake here.
    let both = reqwest::Client::new()
        .post(format!("{}/api/v1/assets/{coral}/quantity", fake.url()))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({ "adjust": -1, "set": 5 }))
        .send()
        .await
        .unwrap();
    assert_eq!(both.status(), 400);
    assert_eq!(fake.stock(&coral), Some(655));

    // A token whose role lacks stock.record, as BAM! refuses it.
    fake.forbid_stock(true);
    let e = bam.use_up(&coral, 1).await.unwrap_err();
    assert!(matches!(e, BamError::Permission(_)), "{e:?}");
    assert!(e.to_string().contains("stock.record"), "{e}");
    assert_eq!(fake.stock(&coral), Some(655));
}

#[test]
fn what_is_left_is_read_from_bams_words() {
    let e = |m: &str| BamError::NotEnough(m.into()).left();
    assert_eq!(e("not enough stock: 680 left"), Some(680));
    assert_eq!(e("not enough stock: 0 left"), Some(0));
    assert_eq!(e("not enough stock"), None);
    assert_eq!(e("not enough stock: lots left"), None);
    assert_eq!(BamError::NotFound.left(), None);
}
