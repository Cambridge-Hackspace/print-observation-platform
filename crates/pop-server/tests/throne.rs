//! Throne's webhooks (#83), signed with a real Ed25519 key pair made here,
//! as Throne signs them: `X-Signature-Ed25519` over the timestamp, ".", and
//! the raw body.

use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use ::tower::ServiceExt as _;
use aws_lc_rs::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use base64::Engine as _;
use http_body_util::BodyExt;
use pop_server::{
    AppState,
    assets::Embedded,
    config, db, router,
    throne::{self, NotThrone, Throne},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;

const SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// A key pair, as Throne holds its own, and its public half as POP is
/// given Throne's: the base64 inside a PEM.
fn keys() -> (Ed25519KeyPair, String) {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let mut spki = SPKI_PREFIX.to_vec();
    spki.extend_from_slice(pair.public_key().as_ref());
    let b64 = base64::engine::general_purpose::STANDARD.encode(spki);
    (pair, b64)
}

fn unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Throne's headers for `body`, signed by `pair` at `at`.
fn signed(pair: &Ed25519KeyPair, at: u64, body: &str) -> (String, String) {
    let t = at.to_string();
    let sig = pair.sign(format!("{t}.{body}").as_bytes());
    (t, hex::encode(sig.as_ref()))
}

fn event(id: &str, kind: &str, data: Value) -> String {
    json!({"contract_version": "1", "event_id": id, "event_type": kind, "data": data}).to_string()
}

fn contribution(id: &str, item: &str, cents: i64) -> String {
    event(
        id,
        "contribution_purchased",
        json!({
            "creator_id": "c1", "creator_username": "cambridgehackspace",
            "gifter_username": "Anonymous", "item_name": item,
            "item_thumbnail_url": "https://example.org/t.png", "amount": cents, "currency": "USD"
        }),
    )
}

struct Pop {
    app: Router,
    db: SqlitePool,
    pair: Ed25519KeyPair,
    coral: i64,
    admin: String,
    member: String,
    _dir: tempfile::TempDir,
}

async fn pop() -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let (pair, public) = keys();
    let coral = sqlx::query(
        "INSERT INTO filament_requests (material, color, asked_by, asked_at, throne_item, \
         goal_cents) VALUES ('PLA', 'Coral', 'Grace Hopper', 1, 'Polymaker Coral PLA 1 kg', 2200)",
    )
    .execute(&db)
    .await
    .unwrap()
    .last_insert_rowid();
    let throne = Throne::from_config(&config::Throne {
        webhook: true,
        public_key: public,
        tolerance_secs: 300,
        wishlist_url: String::new(),
    })
    .unwrap();
    let state = AppState::new(db.clone(), Arc::new(Embedded)).with_throne(throne);
    let mut cookies = Vec::new();
    for (username, name, role) in [
        ("ada", "Ada Lovelace", pop_server::api::Role::Admin),
        ("grace", "Grace Hopper", pop_server::api::Role::Member),
    ] {
        let u = pop_server::users::create(
            &db,
            pop_server::users::NewAccount {
                username,
                name,
                role,
                password: "a long enough password",
            },
            &pop_server::audit::Actor::command_line(),
        )
        .await
        .unwrap();
        cookies.push(format!(
            "pop_session={}",
            pop_server::users::start_session(&db, &u, false)
                .await
                .unwrap()
        ));
    }
    let member = cookies.pop().unwrap();
    let admin = cookies.pop().unwrap();
    Pop {
        app: router(state),
        db,
        pair,
        coral,
        admin,
        member,
        _dir: dir,
    }
}

impl Pop {
    /// Deliver `body` with these headers, from somewhere on the internet.
    async fn deliver(&self, t: Option<&str>, sig: Option<&str>, body: &str) -> (StatusCode, Value) {
        deliver(&self.app, t, sig, body).await
    }

    /// Deliver `body`, signed now with Throne's key.
    async fn send(&self, body: &str) -> (StatusCode, Value) {
        let (t, s) = signed(&self.pair, unix(), body);
        self.deliver(Some(&t), Some(&s), body).await
    }

    async fn coral(&self) -> (i64, Option<i64>) {
        sqlx::query_as("SELECT raised_cents, funded_at FROM filament_requests WHERE id = ?")
            .bind(self.coral)
            .fetch_one(&self.db)
            .await
            .unwrap()
    }

    async fn events(&self) -> Vec<(String, Option<i64>)> {
        sqlx::query_as("SELECT event_id, request_id FROM throne_events ORDER BY received_at, rowid")
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

async fn deliver(
    app: &Router,
    t: Option<&str>,
    sig: Option<&str>,
    body: &str,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/throne/webhook")
        .header("Content-Type", "application/json; charset=utf-8");
    if let Some(t) = t {
        req = req.header("X-Signature-Timestamp", t);
    }
    if let Some(s) = sig {
        req = req.header("X-Signature-Ed25519", s);
    }
    let mut req = req.body(Body::from(body.to_owned())).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo("54.0.0.1:443".parse::<SocketAddr>().unwrap()));
    let res = app.clone().oneshot(req).await.unwrap();
    let code = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_contribution_adds_to_its_requests_funding() {
    let pop = pop().await;
    let (code, body) = pop
        .send(&contribution("ev-1", "Polymaker Coral PLA 1 kg", 500))
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(pop.coral().await, (500, None));
    pop.send(&contribution("ev-2", "Polymaker Coral PLA 1 kg", 1099))
        .await;
    assert_eq!(pop.coral().await, (1599, None));
    assert_eq!(
        pop.events().await,
        [
            ("ev-1".to_owned(), Some(pop.coral)),
            ("ev-2".to_owned(), Some(pop.coral))
        ]
    );
    // Recorded as Throne sent it, whole.
    let kept: String = sqlx::query_scalar("SELECT body FROM throne_events WHERE event_id = 'ev-2'")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(kept, contribution("ev-2", "Polymaker Coral PLA 1 kg", 1099));
}

#[tokio::test]
async fn a_repeat_of_an_event_is_answered_and_changes_nothing() {
    let pop = pop().await;
    let once = contribution("ev-1", "Polymaker Coral PLA 1 kg", 500);
    assert_eq!(pop.send(&once).await.0, StatusCode::OK);
    // Throne sends it again, freshly signed: the same delivery.
    let (code, body) = pop.send(&once).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["already"], true);
    assert_eq!(pop.coral().await, (500, None));
    assert_eq!(pop.events().await.len(), 1);
}

#[tokio::test]
async fn a_crowdfunded_or_bought_gift_funds_its_request() {
    let pop = pop().await;
    pop.send(&contribution("ev-1", "Polymaker Coral PLA 1 kg", 500))
        .await;
    let gift = |id: &str, kind: &str| {
        event(
            id,
            kind,
            json!({"creator_id": "c1", "creator_username": "cambridgehackspace",
                   "item_name": "Polymaker Coral PLA 1 kg", "item_thumbnail_url": "https://example.org/t.png",
                   "price": 2200, "currency": "USD", "is_surprise_gift": false}),
        )
    };
    assert_eq!(
        pop.send(&gift("ev-2", "gift_crowdfunded")).await.0,
        StatusCode::OK
    );
    let (raised, funded) = pop.coral().await;
    assert_eq!(raised, 2200, "funded is the whole price");
    let funded = funded.expect("funded");
    // Bought outright later: still funded when it first was, which is set
    // earlier here, as a second would be too short to tell.
    let _ = funded;
    sqlx::query("UPDATE filament_requests SET funded_at = 1 WHERE id = ?")
        .bind(pop.coral)
        .execute(&pop.db)
        .await
        .unwrap();
    assert_eq!(
        pop.send(&gift("ev-3", "gift_purchased")).await.0,
        StatusCode::OK
    );
    assert_eq!(pop.coral().await, (2200, Some(1)));

    // Bought outright, with nothing chipped in.
    let mint = sqlx::query(
        "INSERT INTO filament_requests (material, color, asked_by, asked_at, throne_item) \
         VALUES ('PETG', 'Mint', 'Alan Turing', 2, 'Mint PETG')",
    )
    .execute(&pop.db)
    .await
    .unwrap()
    .last_insert_rowid();
    let bought = event(
        "ev-4",
        "gift_purchased",
        json!({"item_name": "Mint PETG", "price": 2800, "currency": "USD", "gifter_username": "Jo"}),
    );
    assert_eq!(pop.send(&bought).await.0, StatusCode::OK);
    let (raised, funded): (i64, Option<i64>) =
        sqlx::query_as("SELECT raised_cents, funded_at FROM filament_requests WHERE id = ?")
            .bind(mint)
            .fetch_one(&pop.db)
            .await
            .unwrap();
    assert_eq!(raised, 2800);
    assert!(funded.is_some());
}

#[tokio::test]
async fn an_event_for_no_request_is_kept_and_changes_no_request() {
    let pop = pop().await;
    let (code, _) = pop
        .send(&contribution("ev-1", "Polymaker Coral PLA 1kg", 500))
        .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(pop.coral().await, (0, None), "a name not quite the link's");
    assert_eq!(pop.events().await, [("ev-1".to_owned(), None)]);
    // A kind POP doesn't know is kept too, and does nothing.
    let other = event(
        "ev-2",
        "wishlist_viewed",
        json!({"item_name": "Polymaker Coral PLA 1 kg"}),
    );
    assert_eq!(pop.send(&other).await.0, StatusCode::OK);
    assert_eq!(pop.coral().await, (0, None));
    assert_eq!(pop.events().await.len(), 2);
}

#[tokio::test]
async fn a_delivery_not_signed_by_throne_now_changes_nothing() {
    let pop = pop().await;
    let body = contribution("ev-1", "Polymaker Coral PLA 1 kg", 500);
    let now = unix();
    let (t, s) = signed(&pop.pair, now, &body);
    let (other, _) = keys();
    let (_, someone_elses) = signed(&other, now, &body);
    let tampered = body.replace("500", "50000");
    let (old_t, old_s) = signed(&pop.pair, now - 301, &body);
    let (future_t, future_s) = signed(&pop.pair, now + 301, &body);
    let short = &s[..126];
    // Signed as it is sent, so only the sign can refuse it.
    let plus_t = format!("+{now}");
    let plus_s = hex::encode(
        pop.pair
            .sign(format!("{plus_t}.{body}").as_bytes())
            .as_ref(),
    );
    for (what, t, sig, body) in [
        (
            "a tampered body",
            Some(t.as_str()),
            Some(s.as_str()),
            tampered.as_str(),
        ),
        (
            "another key's signature",
            Some(&t),
            Some(someone_elses.as_str()),
            &body,
        ),
        ("a replay, too old", Some(&old_t), Some(&old_s), &body),
        ("too far ahead", Some(&future_t), Some(&future_s), &body),
        ("no timestamp", None, Some(s.as_str()), &body),
        (
            "a timestamp that isn't one",
            Some("1.7e9"),
            Some(s.as_str()),
            &body,
        ),
        // A sign is not a digit, though Rust would read "+1764633600" as one.
        (
            "a timestamp with a sign",
            Some(plus_t.as_str()),
            Some(plus_s.as_str()),
            &body,
        ),
        ("no signature", Some(&t), None, &body),
        (
            "a signature short of 64 bytes",
            Some(&t),
            Some(short),
            &body,
        ),
        ("a signature that isn't hex", Some(&t), Some("zz"), &body),
    ] {
        let (code, said) = pop.deliver(t, sig, body).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED, "{what}: {said}");
    }
    assert_eq!(pop.coral().await, (0, None));
    assert!(pop.events().await.is_empty(), "nothing is even recorded");
    // At the edge of the window, it is taken.
    let (edge_t, edge_s) = signed(&pop.pair, now - 299, &body);
    assert_eq!(
        pop.deliver(Some(&edge_t), Some(&edge_s), &body).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_signed_delivery_that_isnt_an_event_is_refused() {
    let pop = pop().await;
    for body in ["not json", "{}", r#"{"event_id": "", "event_type": "x"}"#] {
        let (code, said) = pop.send(body).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{body}: {said}");
    }
    assert!(pop.events().await.is_empty());
}

#[tokio::test]
async fn without_the_webhook_set_pop_takes_none() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let app = router(AppState::new(db, Arc::new(Embedded)));
    let (pair, _) = keys();
    let body = contribution("ev-1", "x", 1);
    let (t, s) = signed(&pair, unix(), &body);
    let (code, said) = deliver(&app, Some(&t), Some(&s), &body).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{said}");
}

#[test]
fn the_check_itself_says_why() {
    let (pair, public) = keys();
    let throne = Throne {
        key: throne::key_from(&public).unwrap(),
        tolerance: Duration::from_secs(300),
    };
    let at = SystemTime::now();
    let now = unix();
    let (t, s) = signed(&pair, now, "{}");
    assert_eq!(
        throne::verify(&throne, Some(&t), Some(&s), b"{}", at),
        Ok(())
    );
    assert_eq!(
        throne::verify(&throne, Some(""), Some(&s), b"{}", at),
        Err(NotThrone::NoTimestamp)
    );
    assert_eq!(
        throne::verify(&throne, Some("-5"), Some(&s), b"{}", at),
        Err(NotThrone::NoTimestamp)
    );
    assert_eq!(
        throne::verify(&throne, Some(&t), Some(&s), b"{ }", at),
        Err(NotThrone::BadSignature)
    );
    assert_eq!(
        throne::verify(
            &throne,
            Some(&t),
            Some(&s),
            b"{}",
            at + Duration::from_secs(301)
        ),
        Err(NotThrone::Stale)
    );
}

#[test]
fn throne_s_own_key_is_read_as_published() {
    let published = throne::key_from("").unwrap();
    let pem = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAPXbUfxh7XL4SYUVcfhmYMIbxvtR9E9LDd8gPJ1PwSD8=\n-----END PUBLIC KEY-----\n";
    assert_eq!(throne::key_from(pem).unwrap(), published);
    assert_eq!(throne::key_from(throne::THRONE_KEY).unwrap(), published);
    // Its last bytes, as the base64 says them.
    assert_eq!(&published[..4], &[0x3d, 0x76, 0xd4, 0x7f]);
    for not in ["not base64!", "AAAA", "MCowBQYDK2VwAyEA"] {
        assert!(throne::key_from(not).is_err(), "{not}");
    }
    // An X25519 key is 32 bytes in the same wrapping, for another
    // algorithm: not a key to check signatures with.
    let mut x25519 = base64::engine::general_purpose::STANDARD
        .decode(throne::THRONE_KEY)
        .unwrap();
    x25519[8] = 0x6e;
    let x25519 = base64::engine::general_purpose::STANDARD.encode(x25519);
    assert!(throne::key_from(&x25519).is_err());
}

#[test]
fn a_bad_throne_key_is_a_configuration_error() {
    let e = config::Config::load(None, |k| match k {
        "POP_THRONE_WEBHOOK" => Some("true".into()),
        "POP_THRONE_PUBLIC_KEY" => Some("AAAA".into()),
        _ => None,
    })
    .unwrap_err();
    assert_eq!(e.key, "throne.public_key");
    // Off, a key isn't looked at.
    assert!(
        config::Config::load(None, |k| match k {
            "POP_THRONE_PUBLIC_KEY" => Some("AAAA".into()),
            _ => None,
        })
        .is_ok()
    );
}

// ---- events that match no request (#84) ----------------------------------------

impl Pop {
    async fn as_(
        &self,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(c) = cookie {
            req = req.header("Cookie", c);
        }
        let mut req = match body {
            Some(b) => req
                .header("Content-Type", "application/json")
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

    async fn unmatched(&self) -> Vec<Value> {
        let (code, body) = self
            .as_(
                "GET",
                "/api/admin/throne/unmatched",
                Some(&self.admin),
                None,
            )
            .await;
        assert_eq!(code, StatusCode::OK, "{body}");
        body.as_array().unwrap().clone()
    }

    async fn link(&self, item: &str, request: i64) -> (StatusCode, Value) {
        self.as_(
            "POST",
            "/api/admin/throne/unmatched/link",
            Some(&self.admin),
            Some(json!({"item_name": item, "request": request})),
        )
        .await
    }
}

#[tokio::test]
async fn an_admin_links_waiting_payments_to_a_request_and_none_is_lost() {
    let pop = pop().await;
    assert!(pop.unmatched().await.is_empty());
    // The item was renamed on Throne: its payments match no request now.
    pop.send(&contribution("ev-1", "Coral PLA (1kg)", 500))
        .await;
    pop.send(&contribution("ev-2", "Coral PLA (1kg)", 300))
        .await;
    // And something that names no item at all.
    pop.send(&event("ev-0", "wishlist_viewed", json!({}))).await;
    let crowdfunded = event(
        "ev-3",
        "gift_crowdfunded",
        json!({"item_name": "Coral PLA (1kg)", "price": 2200, "currency": "USD"}),
    );
    pop.send(&crowdfunded).await;
    assert_eq!(pop.coral().await, (0, None));
    let waiting = pop.unmatched().await;
    let coral = waiting
        .iter()
        .find(|w| w["item_name"] == "Coral PLA (1kg)")
        .unwrap();
    assert_eq!(
        (&coral["events"], &coral["cents"], &coral["funded"]),
        (&json!(3), &json!(3000), &json!(true))
    );
    assert!(
        waiting
            .iter()
            .any(|w| w["item_name"].is_null() && w["events"] == 1)
    );

    // Only an admin sees them, or links them.
    let (code, _) = pop
        .as_(
            "GET",
            "/api/admin/throne/unmatched",
            Some(&pop.member),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    let (code, _) = pop
        .as_("GET", "/api/admin/throne/unmatched", None, None)
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    let (code, _) = pop
        .as_(
            "POST",
            "/api/admin/throne/unmatched/link",
            Some(&pop.member),
            Some(json!({"item_name": "Coral PLA (1kg)", "request": pop.coral})),
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    let (code, r) = pop.link("Coral PLA (1kg)", pop.coral).await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(r["throne_item"], "Coral PLA (1kg)");
    // Taken in the order they came: 500 and 300, then funded at the price.
    let (raised, funded) = pop.coral().await;
    assert_eq!(raised, 2200);
    let crowdfunded_at: i64 =
        sqlx::query_scalar("SELECT received_at FROM throne_events WHERE event_id = 'ev-3'")
            .fetch_one(&pop.db)
            .await
            .unwrap();
    assert_eq!(funded, Some(crowdfunded_at), "funded when Throne said so");
    let left = pop.unmatched().await;
    assert_eq!(left.len(), 1, "only the one with no item: {left:?}");
    let taken: Vec<(String, Option<i64>)> = pop.events().await;
    assert!(
        taken
            .iter()
            .filter(|(id, _)| id != "ev-0")
            .all(|(_, r)| *r == Some(pop.coral)),
        "{taken:?}"
    );
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'request_linked'")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert_eq!(
        audit,
        [
            "Ada Lovelace linked Throne's \"Coral PLA (1kg)\" to Grace Hopper's request for Coral PLA, which was linked to \"Polymaker Coral PLA 1 kg\", taking 3 waiting payments ($30.00)"
        ]
    );

    // What comes next under the new name matches at once.
    pop.send(&contribution("ev-4", "Coral PLA (1kg)", 100))
        .await;
    assert_eq!(pop.coral().await.0, 2300);
    assert_eq!(pop.unmatched().await.len(), 1);
}

#[tokio::test]
async fn a_link_that_cant_be_made_changes_nothing() {
    let pop = pop().await;
    pop.send(&contribution("ev-1", "Mint PETG", 500)).await;
    let mint = sqlx::query(
        "INSERT INTO filament_requests (material, color, asked_by, asked_at, throne_item) \
         VALUES ('PETG', 'Mint', 'Alan Turing', 2, 'Mint PETG 1 kg')",
    )
    .execute(&pop.db)
    .await
    .unwrap()
    .last_insert_rowid();
    // Nothing waits for that name.
    let (code, _) = pop.link("No such item", mint).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // No such request.
    let (code, _) = pop.link("Mint PETG", 999).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // An item another request is linked to is that request's.
    sqlx::query("UPDATE filament_requests SET throne_item = 'Mint PETG' WHERE id = ?")
        .bind(pop.coral)
        .execute(&pop.db)
        .await
        .unwrap();
    let (code, r) = pop.link("Mint PETG", mint).await;
    assert_eq!(code, StatusCode::CONFLICT, "{r}");
    assert_eq!(pop.coral().await, (0, None));
    let raised: i64 = sqlx::query_scalar("SELECT raised_cents FROM filament_requests WHERE id = ?")
        .bind(mint)
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(raised, 0);
    assert_eq!(pop.unmatched().await.len(), 1, "still waiting");
}
