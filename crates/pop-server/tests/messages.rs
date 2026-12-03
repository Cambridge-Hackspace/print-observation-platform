//! Personal messages through CS:S's notification relay (#70).
//!
//! The CS:S here exists only in this file. It gives POP a token only by the
//! client-credentials grant with `notify:members` and POP's own client id
//! and secret, takes `PUT /api/notify/kinds` and
//! `POST /api/notify/members/{sub}` only with a token it gave, and answers
//! each message as the test scripts it.
//!
//! WHAT THIS DOES NOT PROVE: that a real CS:S answers as this one does
//! (cooperative-systems-spaces docs/oidc-provider.md, "Messaging members",
//! is what it is built from), or that a member receives anything: CS:S's
//! answer is the same whether they do or not, by design.

use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use pop_server::{
    api::Role,
    audit::Actor,
    config::Provider,
    db,
    messages::{KINDS, Message, Messages, TRIES, again_after},
    sign_in::SignIns,
    users::{self, NewAccount},
};
use rsa::{RsaPrivateKey, pkcs1::DecodeRsaPrivateKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use sqlx::SqlitePool;

const KEY: &str = include_str!("fixtures/oidc-test-key.pem");
const SUB: &str = "6f1c2d3e-0000-4000-8000-00000000beef";
const SECRET: &str = "s3cret";

#[derive(Default)]
struct Css {
    issuer: String,
    key: Option<RsaPrivateKey>,
    tokens: Mutex<Vec<String>>,
    scopes: Mutex<Vec<String>>,
    kinds: Mutex<Vec<Value>>,
    /// Each message: the sub it named, and its body.
    sent: Mutex<Vec<(String, Value)>>,
    /// How to answer the next messages; 202 once these are spent.
    answers: Mutex<VecDeque<StatusCode>>,
}

struct Fake {
    css: Arc<Css>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn b64(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

async fn discovery(State(p): State<Arc<Css>>) -> Response {
    let i = &p.issuer;
    Json(json!({
        "issuer": i, "authorization_endpoint": format!("{i}/authorize"),
        "token_endpoint": format!("{i}/token"), "jwks_uri": format!("{i}/jwks"),
        "response_types_supported": ["code"], "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
    }))
    .into_response()
}

async fn jwks(State(p): State<Arc<Css>>) -> Response {
    let public = p.key.as_ref().unwrap().to_public_key();
    Json(json!({"keys": [{
        "kty": "RSA", "use": "sig", "alg": "RS256", "kid": "test-1",
        "n": b64(&public.n().to_bytes_be()), "e": b64(&public.e().to_bytes_be()),
    }]}))
    .into_response()
}

async fn token(State(p): State<Arc<Css>>, Form(f): Form<HashMap<String, String>>) -> Response {
    p.scopes
        .lock()
        .unwrap()
        .push(f.get("scope").cloned().unwrap_or_default());
    if f.get("grant_type").map(String::as_str) != Some("client_credentials")
        || f.get("scope").map(String::as_str) != Some("notify:members")
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_scope"})),
        )
            .into_response();
    }
    let mut tokens = p.tokens.lock().unwrap();
    let t = format!("notify-token-{}", tokens.len());
    tokens.push(t.clone());
    Json(json!({"access_token": t, "token_type": "Bearer", "expires_in": 3600})).into_response()
}

fn believed(p: &Css, headers: &HeaderMap) -> bool {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    p.tokens
        .lock()
        .unwrap()
        .iter()
        .any(|t| auth == format!("Bearer {t}"))
}

async fn kinds(State(p): State<Arc<Css>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if !believed(&p, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    *p.kinds.lock().unwrap() = b["kinds"].as_array().cloned().unwrap_or_default();
    StatusCode::NO_CONTENT.into_response()
}

async fn member(
    State(p): State<Arc<Css>>,
    headers: HeaderMap,
    Path(sub): Path<String>,
    Json(b): Json<Value>,
) -> Response {
    if !believed(&p, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    p.sent.lock().unwrap().push((sub, b));
    let code = p
        .answers
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or(StatusCode::ACCEPTED);
    (code, Json(json!({"id": "m-1"}))).into_response()
}

impl Fake {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let css = Arc::new(Css {
            issuer,
            key: Some(RsaPrivateKey::from_pkcs1_pem(KEY).unwrap()),
            ..Css::default()
        });
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .route("/api/notify/kinds", put(kinds))
            .route("/api/notify/members/{sub}", post(member))
            .with_state(css.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { css, task }
    }

    fn sent(&self) -> Vec<(String, Value)> {
        self.css.sent.lock().unwrap().clone()
    }

    fn answer(&self, codes: &[StatusCode]) {
        self.css.answers.lock().unwrap().extend(codes);
    }
}

/// A log destination the test can read back.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
    fn install(&self) -> tracing::subscriber::DefaultGuard {
        let sink = self.clone();
        tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_writer(move || sink.clone())
                .finish(),
        )
    }
}

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    fake: Fake,
    messages: Messages,
    bo: i64,
}

async fn pop(linked: bool) -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let bo = users::create(
        &db,
        NewAccount {
            username: "bo",
            name: "Bo",
            role: Role::Member,
            password: "a long enough password",
        },
        &Actor::command_line(),
    )
    .await
    .unwrap()
    .id;
    if linked {
        sqlx::query(
            "INSERT INTO user_identities (provider, subject, user_id, created_at, last_sign_in_at) \
             VALUES ('css', ?, ?, 0, 0)",
        )
        .bind(SUB)
        .bind(bo)
        .execute(&db)
        .await
        .unwrap();
    }
    let fake = Fake::start().await;
    let mut p: Provider = toml::from_str(&format!(
        "id = \"css\"\nlabel = \"CS:S\"\nissuer = \"{}\"\nclient_id = \"pop\"\n",
        fake.css.issuer
    ))
    .unwrap();
    p.client_secret = SECRET.into();
    let sign_ins = SignIns::new(vec![p], "https://pop.example.org");
    let messages = Messages::new(db.clone(), sign_ins, "css", "https://pop.example.org/");
    Pop {
        _dir: dir,
        db,
        fake,
        messages,
        bo,
    }
}

fn done(user_id: i64, key: &str) -> Message {
    Message {
        user_id,
        kind: "print.done",
        title: "Your print is done".into(),
        body: Some("benchy.gcode on the Voron 2.4.".into()),
        high: false,
        dedupe_key: key.into(),
    }
}

/// (attempts, next_at, sent_at, failed, last_error) of message `id`.
type Row = (
    i64,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<String>,
);

async fn row(db: &SqlitePool, id: i64) -> Row {
    sqlx::query_as(
        "SELECT attempts, next_at, sent_at, failed, last_error FROM messages WHERE id = ?",
    )
    .bind(id)
    .fetch_one(db)
    .await
    .unwrap()
}

#[tokio::test]
async fn pop_names_its_kinds_and_hands_a_message_over_by_the_members_cs_s_id_alone() {
    let pop = pop(true).await;
    pop.messages.declare().await.unwrap();
    let declared: Vec<Value> = KINDS
        .iter()
        .map(|(k, l)| json!({"kind": k, "label": l}))
        .collect();
    assert_eq!(*pop.fake.css.kinds.lock().unwrap(), declared);
    assert_eq!(
        KINDS.map(|k| k.0),
        [
            "print.done",
            "print.needs_hand",
            "queue.your_turn",
            "request.arrived"
        ]
    );

    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    // The same event again is not a second message.
    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    assert!(pop.fake.sent().is_empty(), "kept, not yet handed over");
    assert_eq!(pop.messages.deliver_due(i64::MAX / 2).await.unwrap(), 1);
    assert_eq!(
        pop.fake.sent(),
        [(
            SUB.to_owned(),
            json!({"kind": "print.done", "title": "Your print is done",
                   "body": "benchy.gcode on the Voron 2.4.", "urgency": "normal",
                   "dedupe_key": "pop-message-1", "link": "https://pop.example.org"})
        )]
    );
    // Taken: not handed over again, even when the event is seen again.
    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    assert_eq!(pop.messages.deliver_due(i64::MAX / 2).await.unwrap(), 0);
    assert_eq!(pop.fake.sent().len(), 1);
    let (attempts, next_at, sent_at, failed, _) = row(&pop.db, 1).await;
    assert_eq!((attempts, next_at, failed), (1, None, None));
    assert!(sent_at.is_some());
    // Every token POP asked for was for messaging, by its own grant.
    assert!(
        pop.fake
            .css
            .scopes
            .lock()
            .unwrap()
            .iter()
            .all(|s| s == "notify:members")
    );

    // POP holds no address for the member: a message names an account, and
    // nothing in POP's database is a place to send one.
    let cols: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('messages') ORDER BY cid")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert_eq!(
        cols,
        [
            "id",
            "user_id",
            "kind",
            "title",
            "body",
            "urgency",
            "dedupe_key",
            "created_at",
            "attempts",
            "next_at",
            "sent_at",
            "failed",
            "last_error"
        ]
    );
    let everywhere: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.name, p.name FROM sqlite_master m, pragma_table_info(m.name) p \
         WHERE m.type = 'table'",
    )
    .fetch_all(&pop.db)
    .await
    .unwrap();
    let addressy: Vec<(String, String)> = everywhere
        .iter()
        .filter(|(_, c)| {
            [
                "email", "mail", "phone", "push", "endpoint", "smtp", "address",
            ]
            .iter()
            .any(|w| c.contains(w))
        })
        .cloned()
        .collect();
    // Each place one could be, and whether it is a member's: a kiosk's own
    // network address is not; an address a member gives POP for its own
    // email, used only without CS:S (#70), is; so is a phone's push
    // subscription, which the issue offers either way, opt-in per phone. A
    // new one is a new decision, and fails here until it is made.
    let known = [
        ("kiosks", "last_address", false),
        ("member_emails", "address", true),
        ("push_subscriptions", "endpoint", true),
    ];
    assert_eq!(
        addressy,
        known
            .iter()
            .map(|(t, c, _)| ((*t).to_owned(), (*c).to_owned()))
            .collect::<Vec<_>>()
    );
    // And with CS:S relaying, every member's one is empty: POP was given no
    // address, and no phone asked for alerts.
    for (table, column, _) in known.iter().filter(|k| k.2) {
        let held: i64 = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM {table} WHERE {column} IS NOT NULL"
        ))
        .fetch_one(&pop.db)
        .await
        .unwrap();
        assert_eq!(held, 0, "{table}.{column}");
    }
}

#[tokio::test]
async fn a_message_the_relay_cannot_take_is_tried_again_later_and_logged() {
    let logs = Logs::default();
    let _guard = logs.install();
    let pop = pop(true).await;
    pop.fake.answer(&[
        StatusCode::SERVICE_UNAVAILABLE,
        StatusCode::TOO_MANY_REQUESTS,
    ]);
    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    let at = 1_000_000_000_000;
    assert_eq!(pop.messages.deliver_due(at).await.unwrap(), 0);
    let (attempts, next_at, sent_at, failed, last_error) = row(&pop.db, 1).await;
    assert_eq!(
        (attempts, next_at, sent_at, failed),
        (1, Some(at + 30), None, None)
    );
    assert!(last_error.unwrap().contains("503"));
    assert!(
        logs.text().contains("WARN")
            && logs.text().contains("message 1 (print.done) to member")
            && logs.text().contains("503 Service Unavailable")
            && logs.text().contains("trying again in 30 s"),
        "{}",
        logs.text()
    );
    // Not before then.
    assert_eq!(pop.messages.deliver_due(at + 29).await.unwrap(), 0);
    assert_eq!(pop.fake.sent().len(), 1);
    // Then, over its limit: later again, twice as long.
    assert_eq!(pop.messages.deliver_due(at + 30).await.unwrap(), 0);
    assert_eq!(row(&pop.db, 1).await.1, Some(at + 30 + 60));
    assert!(
        logs.text().contains("429 Too Many Requests"),
        "{}",
        logs.text()
    );
    // And then taken, under the same key, so CS:S sends it once at most.
    assert_eq!(pop.messages.deliver_due(at + 90).await.unwrap(), 1);
    let sent = pop.fake.sent();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|(_, b)| b["dedupe_key"] == "pop-message-1"));
    let (attempts, next_at, sent_at, failed, _) = row(&pop.db, 1).await;
    assert_eq!(
        (attempts, next_at, sent_at, failed),
        (3, None, Some(at + 90), None)
    );
}

#[tokio::test]
async fn a_message_is_given_up_after_its_tries_and_a_refused_one_at_once() {
    let logs = Logs::default();
    let _guard = logs.install();
    assert_eq!(
        (1..=TRIES).map(again_after).collect::<Vec<_>>(),
        [30, 60, 120, 240, 480, 960, 1920, 3600]
    );
    assert_eq!(again_after(30), 3600, "never more than an hour");
    let pop = pop(true).await;
    pop.fake
        .answer(&vec![StatusCode::BAD_GATEWAY; TRIES as usize]);
    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    let mut at = 1_000_000_000_000;
    for n in 1..=TRIES {
        assert_eq!(pop.messages.deliver_due(at).await.unwrap(), 0);
        if n < TRIES {
            at += again_after(n);
        }
    }
    let (attempts, next_at, sent_at, failed, _) = row(&pop.db, 1).await;
    assert_eq!((attempts, next_at, sent_at), (TRIES, None, None));
    assert!(failed.unwrap().contains("502"));
    assert!(
        logs.text().contains("ERROR") && logs.text().contains("given up after 8 tries"),
        "{}",
        logs.text()
    );
    assert_eq!(pop.fake.sent().len(), TRIES as usize);
    assert_eq!(pop.messages.deliver_due(i64::MAX / 2).await.unwrap(), 0);
    assert_eq!(pop.fake.sent().len(), TRIES as usize, "not tried again");

    // Refused for what it is: given up at once.
    pop.fake.answer(&[StatusCode::BAD_REQUEST]);
    pop.messages.send(done(pop.bo, "done:2")).await.unwrap();
    assert_eq!(pop.messages.deliver_due(at).await.unwrap(), 0);
    let (attempts, next_at, _, failed, _) = row(&pop.db, 2).await;
    assert_eq!((attempts, next_at), (1, None));
    assert!(failed.unwrap().contains("400"));
    assert!(logs.text().contains("not tried again"), "{}", logs.text());
}

#[tokio::test]
async fn a_token_cs_s_stopped_believing_is_asked_for_again_once() {
    let pop = pop(true).await;
    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    assert_eq!(pop.messages.deliver_due(i64::MAX / 2).await.unwrap(), 1);
    pop.fake.css.tokens.lock().unwrap().clear();
    pop.messages.send(done(pop.bo, "done:2")).await.unwrap();
    assert_eq!(pop.messages.deliver_due(i64::MAX / 2).await.unwrap(), 1);
    assert_eq!(pop.fake.css.scopes.lock().unwrap().len(), 2);
    assert_eq!(pop.fake.sent().len(), 2);
}

#[tokio::test]
async fn a_member_cs_s_cannot_be_told_of_is_given_up_without_asking() {
    let pop = pop(false).await;
    pop.messages.send(done(pop.bo, "done:1")).await.unwrap();
    assert_eq!(pop.messages.deliver_due(i64::MAX / 2).await.unwrap(), 0);
    let (attempts, next_at, sent_at, failed, _) = row(&pop.db, 1).await;
    assert_eq!(
        (attempts, next_at, sent_at, failed.as_deref()),
        (
            1,
            None,
            None,
            Some("the member has never signed in with CS:S")
        )
    );
    assert!(pop.fake.sent().is_empty());
    assert!(
        pop.fake.css.scopes.lock().unwrap().is_empty(),
        "nor a token asked for"
    );
}
