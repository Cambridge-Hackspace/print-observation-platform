//! Alerts on a member's phone by web push (#70).
//!
//! The push service here exists only in this file, and stands in for the
//! phone too: it holds the phone's private key, and opens what POP sends
//! with its own reading of RFC 8291 (written here again, not taken from
//! POP's, so the two must agree). It checks POP's VAPID signature against
//! the key POP serves.
//!
//! WHAT THIS DOES NOT PROVE: that FCM, Mozilla's or Apple's push service
//! takes POP's requests (their documented headers are what is sent), or
//! that a phone shows the alert (web/public/sw.js does that, and is a
//! browser's to run).

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey},
    hkdf::{HKDF_SHA256, KeyType, Salt},
    signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as Verify},
};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, State},
    http::{HeaderMap, Method, Request, StatusCode, header},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::BodyExt;
use pop_server::{
    AppState,
    api::Role,
    assets::Embedded,
    audit::Actor,
    config, db,
    messages::{Message, Messages},
    push::Pusher,
    router,
    sign_in::SignIns,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

const LOCAL: &str = "192.168.1.40:5000";

/// One push as the service took it.
#[derive(Debug, Clone)]
struct Pushed {
    path: String,
    headers: HeaderMap,
    body: Vec<u8>,
}

#[derive(Default)]
struct Service {
    pushed: Mutex<Vec<Pushed>>,
    /// How to answer; 201 when unset.
    answer: Mutex<Option<StatusCode>>,
}

async fn take(
    State(s): State<Arc<Service>>,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let answer = s.answer.lock().unwrap().unwrap_or(StatusCode::CREATED);
    if answer.is_success() {
        s.pushed.lock().unwrap().push(Pushed {
            path: uri.path().to_owned(),
            headers,
            body: body.to_vec(),
        });
    }
    answer
}

/// A phone: its push keys.
struct Phone {
    private: PrivateKey,
    public: Vec<u8>,
    auth: [u8; 16],
}

impl Phone {
    fn new() -> Self {
        let private = PrivateKey::generate(&ECDH_P256).unwrap();
        let public = private.compute_public_key().unwrap().as_ref().to_vec();
        let mut auth = [0u8; 16];
        aws_lc_rs::rand::fill(&mut auth).unwrap();
        Self {
            private,
            public,
            auth,
        }
    }

    /// Its subscription, as a browser's `toJSON()` gives it.
    fn subscription(&self, endpoint: &str) -> Value {
        json!({
            "endpoint": endpoint,
            "keys": {
                "p256dh": URL_SAFE_NO_PAD.encode(&self.public),
                "auth": URL_SAFE_NO_PAD.encode(self.auth),
            },
        })
    }

    /// Open an aes128gcm push body, as RFC 8291 and RFC 8188 say a user
    /// agent does.
    fn open(&self, body: &[u8]) -> Vec<u8> {
        struct Len(usize);
        impl KeyType for Len {
            fn len(&self) -> usize {
                self.0
            }
        }
        let salt = &body[..16];
        let rs = u32::from_be_bytes(body[16..20].try_into().unwrap());
        assert_eq!(rs, 4096);
        let idlen = body[20] as usize;
        assert_eq!(idlen, 65);
        let as_public = &body[21..21 + idlen];
        let mut record = body[21 + idlen..].to_vec();
        let ecdh = agreement::agree(
            &self.private,
            UnparsedPublicKey::new(&ECDH_P256, as_public),
            (),
            |s| Ok(s.to_vec()),
        )
        .unwrap();
        let okm = |prk: &aws_lc_rs::hkdf::Prk, info: &[&[u8]], n: usize| {
            let mut out = vec![0; n];
            prk.expand(info, Len(n)).unwrap().fill(&mut out).unwrap();
            out
        };
        let prk_key = Salt::new(HKDF_SHA256, &self.auth).extract(&ecdh);
        let mut key_info = b"WebPush: info\0".to_vec();
        key_info.extend_from_slice(&self.public);
        key_info.extend_from_slice(as_public);
        let ikm = okm(&prk_key, &[&key_info], 32);
        let prk = Salt::new(HKDF_SHA256, salt).extract(&ikm);
        let cek = okm(&prk, &[b"Content-Encoding: aes128gcm\0"], 16);
        let nonce = okm(&prk, &[b"Content-Encoding: nonce\0"], 12);
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).unwrap());
        let plain = key
            .open_in_place(
                Nonce::try_assume_unique_for_key(&nonce).unwrap(),
                Aad::empty(),
                &mut record,
            )
            .expect("encrypted for this phone");
        // The last record ends 0x02, then any padding of zeros.
        let end = plain.iter().rposition(|&b| b != 0).unwrap();
        assert_eq!(plain[end], 2, "the last record's delimiter");
        plain[..end].to_vec()
    }
}

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    app: Router,
    messages: Messages,
    service: Arc<Service>,
    origin: String,
    grace: String,
    grace_id: i64,
    alan: String,
}

async fn account(db: &SqlitePool, username: &'static str) -> (String, i64) {
    let u = users::create(
        db,
        NewAccount {
            username,
            name: username,
            role: Role::Member,
            password: "a long enough password",
        },
        &Actor::command_line(),
    )
    .await
    .unwrap();
    let t = users::start_session(db, &u, false).await.unwrap();
    (format!("pop_session={t}"), u.id)
}

/// POP with messages through CS:S's relay, and alerts beside them: pushed
/// to the push service here, as if it were one browsers use.
async fn pop() -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let (grace, grace_id) = account(&db, "grace").await;
    let (alan, _) = account(&db, "alan").await;
    let service = Arc::new(Service::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let app = Router::new()
        .route("/push/{id}", post(take))
        .with_state(service.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let pusher = Pusher::load(db.clone(), "https://pop.example.org", &[&origin])
        .await
        .unwrap();
    let messages = Messages::new(
        db.clone(),
        SignIns::new(vec![], "https://pop.example.org"),
        "css",
        "https://pop.example.org/",
    )
    .with_push(pusher.clone());
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_messages("CS:S")
        .with_push(pusher);
    Pop {
        _dir: dir,
        app: router(state),
        db,
        messages,
        service,
        origin,
        grace,
        grace_id,
        alan,
    }
}

impl Pop {
    async fn send(
        &self,
        method: Method,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie);
        let mut req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn message(&self, key: &str) {
        self.messages
            .send(Message {
                user_id: self.grace_id,
                kind: "print.done",
                title: "Your print is done".into(),
                body: Some("benchy.gcode on the Voron 2.4.".into()),
                high: true,
                dedupe_key: key.into(),
            })
            .await
            .unwrap();
    }

    async fn until_pushed(&self, n: usize) -> Vec<Pushed> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let p = self.service.pushed.lock().unwrap().clone();
            if p.len() >= n {
                return p;
            }
            assert!(tokio::time::Instant::now() < deadline, "pushed {}", p.len());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn phones(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM push_subscriptions")
            .fetch_one(&self.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_phone_that_allows_alerts_is_sent_each_message_encrypted_for_it() {
    let pop = pop().await;
    let (code, key) = pop
        .send(Method::GET, "/api/push/key", &pop.grace, None)
        .await;
    assert_eq!(code, StatusCode::OK);
    let key = URL_SAFE_NO_PAD
        .decode(key["key"].as_str().unwrap())
        .unwrap();
    assert_eq!((key.len(), key[0]), (65, 4), "uncompressed P-256");

    let phone = Phone::new();
    let endpoint = format!("{}/push/grace-phone", pop.origin);
    let (code, body) = pop
        .send(
            Method::POST,
            "/api/me/push",
            &pop.grace,
            Some(phone.subscription(&endpoint)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{body}");

    pop.message("done:1").await;
    let pushed = pop.until_pushed(1).await;
    let p = &pushed[0];
    assert_eq!(p.path, "/push/grace-phone");
    assert_eq!(p.headers["content-encoding"], "aes128gcm");
    assert_eq!(p.headers["urgency"], "high");
    assert_eq!(p.headers["ttl"], "86400");
    // What the phone reads, and only the phone can.
    let alert: Value = serde_json::from_slice(&phone.open(&p.body)).unwrap();
    assert_eq!(
        alert,
        json!({
            "title": "Your print is done",
            "body": "benchy.gcode on the Voron 2.4.",
            "url": "https://pop.example.org/",
            "tag": "done:1",
        })
    );
    // Signed by POP, for this push service.
    let auth = p.headers["authorization"].to_str().unwrap();
    let (t, k) = auth
        .strip_prefix("vapid t=")
        .and_then(|r| r.split_once(", k="))
        .unwrap();
    assert_eq!(URL_SAFE_NO_PAD.decode(k).unwrap(), key);
    let mut parts = t.rsplitn(2, '.');
    let (sig, signed) = (parts.next().unwrap(), parts.next().unwrap());
    Verify::new(&ECDSA_P256_SHA256_FIXED, &key)
        .verify(signed.as_bytes(), &URL_SAFE_NO_PAD.decode(sig).unwrap())
        .expect("POP's signature");
    let claims: Value = serde_json::from_slice(
        &URL_SAFE_NO_PAD
            .decode(signed.split('.').nth(1).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(claims["aud"], pop.origin);
    assert_eq!(claims["sub"], "https://pop.example.org");

    // The same event again pushes nothing more.
    pop.message("done:1").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(pop.service.pushed.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn pop_takes_a_phone_only_at_a_push_service_and_with_keys_it_can_use() {
    let pop = pop().await;
    let phone = Phone::new();
    // Anywhere else, its own network included, is refused.
    for endpoint in [
        "http://192.168.1.20/push/x",
        "https://pop.example.org/push/x",
        "nonsense",
    ] {
        let (code, _) = pop
            .send(
                Method::POST,
                "/api/me/push",
                &pop.grace,
                Some(phone.subscription(endpoint)),
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{endpoint}");
    }
    let endpoint = format!("{}/push/x", pop.origin);
    let mut bad = phone.subscription(&endpoint);
    bad["keys"]["p256dh"] = json!(URL_SAFE_NO_PAD.encode([4u8; 65]));
    assert_eq!(
        pop.send(Method::POST, "/api/me/push", &pop.grace, Some(bad))
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "a key not on the curve"
    );
    let mut short = phone.subscription(&endpoint);
    short["keys"]["auth"] = json!("AAAA");
    assert_eq!(
        pop.send(Method::POST, "/api/me/push", &pop.grace, Some(short))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(pop.phones().await, 0, "none of them kept");
}

#[tokio::test]
async fn a_phone_that_stops_alerts_or_whose_push_service_says_it_has_gone_is_sent_no_more() {
    let pop = pop().await;
    let (one, two) = (Phone::new(), Phone::new());
    let (e1, e2) = (
        format!("{}/push/one", pop.origin),
        format!("{}/push/two", pop.origin),
    );
    pop.send(
        Method::POST,
        "/api/me/push",
        &pop.grace,
        Some(one.subscription(&e1)),
    )
    .await;
    pop.send(
        Method::POST,
        "/api/me/push",
        &pop.grace,
        Some(two.subscription(&e2)),
    )
    .await;
    assert_eq!(pop.phones().await, 2);
    // Another member can't stop her phone's alerts.
    pop.send(
        Method::DELETE,
        "/api/me/push",
        &pop.alan,
        Some(json!({ "endpoint": e1 })),
    )
    .await;
    assert_eq!(pop.phones().await, 2);
    // She stops one herself.
    let (code, _) = pop
        .send(
            Method::DELETE,
            "/api/me/push",
            &pop.grace,
            Some(json!({ "endpoint": e1 })),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    assert_eq!(pop.phones().await, 1);
    pop.message("done:1").await;
    let pushed = pop.until_pushed(1).await;
    assert_eq!(pushed[0].path, "/push/two");
    // The other is gone, says its push service: forgotten.
    *pop.service.answer.lock().unwrap() = Some(StatusCode::GONE);
    pop.message("done:2").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while pop.phones().await > 0 {
        assert!(tokio::time::Instant::now() < deadline, "never forgotten");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn where_pop_sends_no_messages_it_offers_no_alerts() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let (grace, _) = account(&db, "grace").await;
    let app = router(
        AppState::new(db.clone(), Arc::new(Embedded)).with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        }),
    );
    let pop = Pop {
        _dir: dir,
        db,
        app,
        messages: Messages::new(
            sqlx::SqlitePool::connect_lazy("sqlite::memory:").unwrap(),
            SignIns::new(vec![], "https://pop.example.org"),
            "css",
            "",
        ),
        service: Arc::new(Service::default()),
        origin: String::new(),
        grace: grace.clone(),
        grace_id: 0,
        alan: grace,
    };
    assert_eq!(
        pop.send(Method::GET, "/api/push/key", &pop.grace, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let phone = Phone::new();
    let (code, _) = pop
        .send(
            Method::POST,
            "/api/me/push",
            &pop.grace,
            Some(phone.subscription("https://fcm.googleapis.com/fcm/send/x")),
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(pop.phones().await, 0);
}

#[tokio::test]
async fn the_fake_phone_cant_open_what_wasnt_encrypted_for_it() {
    // The oracle the first test leans on: a body for another phone must
    // not open as if it were this one's.
    let (mine, theirs) = (Phone::new(), Phone::new());
    let body = pop_server::push::encrypt(b"hello", &theirs.public, &theirs.auth).unwrap();
    assert_eq!(theirs.open(&body), b"hello");
    let opened = std::panic::catch_unwind(|| mine.open(&body));
    assert!(opened.is_err(), "opened a body encrypted for another phone");
}

#[tokio::test]
async fn a_phone_kept_at_a_push_service_pop_no_longer_allows_is_forgotten_and_sent_nothing() {
    let pop = pop().await;
    let phone = Phone::new();
    // Kept before the push services changed: say, by an older POP.
    sqlx::query(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, created_at) VALUES (?, ?, ?, ?, 0)",
    )
    .bind(pop.grace_id)
    .bind("http://192.168.1.20/push/x")
    .bind(&phone.public)
    .bind(phone.auth.as_slice())
    .execute(&pop.db)
    .await
    .unwrap();
    pop.message("done:1").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while pop.phones().await > 0 {
        assert!(tokio::time::Instant::now() < deadline, "never forgotten");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(pop.service.pushed.lock().unwrap().is_empty());
}
