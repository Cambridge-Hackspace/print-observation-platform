//! Personal messages by POP's own email, when it runs without CS:S (#70).
//!
//! The SMTP server here exists only in this file: it speaks as much SMTP as
//! a client needs to hand over a message, keeps what it is given, and
//! answers each message as the test scripts it.
//!
//! WHAT THIS DOES NOT PROVE: that a real SMTP server takes POP's email (it
//! is lettre's, over STARTTLS or TLS, which this plain-text server can't
//! show), or that it reaches an inbox.

use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_server::{
    AppState,
    api::Role,
    assets::Embedded,
    audit::Actor,
    config::{self, EmailSecurity},
    db,
    messages::{Mailer, Message, Messages},
    router,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

const LOCAL: &str = "192.168.1.40:5000";

/// One email as the server took it.
#[derive(Debug, Clone)]
struct Mail {
    to: String,
    data: String,
}

impl Mail {
    /// Its text as a mail client shows it: quoted-printable's soft breaks
    /// and escapes undone (lettre sends a long line so).
    fn text(&self) -> String {
        self.data.replace("=\r\n", "").replace("=3D", "=")
    }
}

#[derive(Default)]
struct Smtp {
    mail: Mutex<Vec<Mail>>,
    /// How to answer each message's end of data; 250 once these are spent.
    answers: Mutex<VecDeque<&'static str>>,
}

impl Smtp {
    async fn start() -> (Arc<Self>, u16) {
        let me = Arc::new(Self::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let s = me.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let s = s.clone();
                tokio::spawn(async move { s.serve(sock).await });
            }
        });
        (me, port)
    }

    async fn serve(&self, sock: tokio::net::TcpStream) {
        let (read, mut write) = sock.into_split();
        let mut read = BufReader::new(read);
        let _ = write.write_all(b"220 fake ESMTP\r\n").await;
        let mut to = String::new();
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).await.unwrap_or(0) == 0 {
                return;
            }
            let cmd = line.trim_end().to_ascii_uppercase();
            let reply: String = if cmd.starts_with("EHLO") || cmd.starts_with("HELO") {
                "250-fake\r\n250 8BITMIME\r\n".into()
            } else if cmd.starts_with("MAIL FROM") {
                "250 OK\r\n".into()
            } else if cmd.starts_with("RCPT TO") {
                to = line.trim_end()[8..]
                    .trim()
                    .trim_matches(['<', '>'])
                    .to_owned();
                "250 OK\r\n".into()
            } else if cmd == "DATA" {
                let _ = write.write_all(b"354 go on\r\n").await;
                let mut data = String::new();
                loop {
                    let mut l = String::new();
                    if read.read_line(&mut l).await.unwrap_or(0) == 0 {
                        return;
                    }
                    if l == ".\r\n" {
                        break;
                    }
                    data.push_str(&l);
                }
                let answer = self.answers.lock().unwrap().pop_front().unwrap_or("250 OK");
                if answer.starts_with('2') {
                    self.mail.lock().unwrap().push(Mail {
                        to: to.clone(),
                        data,
                    });
                }
                format!("{answer}\r\n")
            } else if cmd == "QUIT" {
                let _ = write.write_all(b"221 bye\r\n").await;
                return;
            } else if cmd == "RSET" || cmd == "NOOP" {
                "250 OK\r\n".into()
            } else {
                "502 not here\r\n".into()
            };
            if write.write_all(reply.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    fn mail(&self) -> Vec<Mail> {
        self.mail.lock().unwrap().clone()
    }
}

struct Pop {
    _dir: tempfile::TempDir,
    db: SqlitePool,
    app: Router,
    smtp: Arc<Smtp>,
    messages: Messages,
    grace: String,
    grace_id: i64,
}

fn mailer(port: u16) -> Mailer {
    Mailer::new(&config::Email {
        host: "127.0.0.1".into(),
        port,
        security: EmailSecurity::None,
        username: String::new(),
        password: String::new(),
        from: "POP <pop@example.org>".into(),
    })
    .unwrap()
}

/// POP emailing members itself; or, `relay`, with CS:S's relay set and an
/// SMTP server it must not use.
async fn pop(relay: bool) -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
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
    let t = users::start_session(&db, &u, false).await.unwrap();
    let (smtp, port) = Smtp::start().await;
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_public_url("https://pop.example.org/");
    let state = if relay {
        state.with_messages("CS:S")
    } else {
        state.with_email(mailer(port))
    };
    Pop {
        _dir: dir,
        app: router(state),
        messages: Messages::email(db.clone(), mailer(port), "https://pop.example.org/"),
        db,
        smtp,
        grace: format!("pop_session={t}"),
        grace_id: u.id,
    }
}

impl Pop {
    async fn send(
        &self,
        method: Method,
        uri: &str,
        signed_in: bool,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if signed_in {
            req = req.header(header::COOKIE, &self.grace);
        }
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

    async fn give(&self, address: &str) -> (StatusCode, Value) {
        self.send(
            Method::PUT,
            "/api/me/messages/email",
            true,
            Some(json!({ "address": address })),
        )
        .await
    }

    /// The token in the last link POP emailed.
    fn token(&self) -> String {
        let mail = self.smtp.mail();
        let data = mail.last().unwrap().text();
        let at = data.find("#confirm-email/").expect("a link to confirm") + "#confirm-email/".len();
        data[at..at + 64].to_owned()
    }

    async fn message(&self, kind: &'static str, key: &str) {
        self.messages
            .send(Message {
                user_id: self.grace_id,
                kind,
                title: format!("About your print: {kind}"),
                body: Some("benchy.gcode on the Voron 2.4.".into()),
                high: false,
                dedupe_key: key.into(),
            })
            .await
            .unwrap();
    }

    /// (sent_at, failed) of each message, in order.
    async fn outcomes(&self) -> Vec<(Option<i64>, Option<String>)> {
        sqlx::query_as("SELECT sent_at, failed FROM messages ORDER BY id")
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_member_confirms_their_address_and_is_emailed_what_they_want() {
    let pop = pop(false).await;
    let (code, mine) = pop.send(Method::GET, "/api/me/messages", true, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(mine["via"], "email");
    assert_eq!(mine["email"], Value::Null);
    let kinds: Vec<(&str, bool)> = mine["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| (k["kind"].as_str().unwrap(), k["wanted"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("print.done", true),
            ("print.needs_hand", true),
            ("queue.your_turn", true),
            ("request.arrived", true)
        ]
    );

    // An address that isn't one is refused, and nothing is emailed.
    assert_eq!(pop.give("grace at home").await.0, StatusCode::BAD_REQUEST);
    assert!(pop.smtp.mail().is_empty());

    // Given, a link is emailed there, and nothing else until it's followed.
    assert_eq!(
        pop.give(" grace@example.org ").await.0,
        StatusCode::ACCEPTED
    );
    let link = pop.smtp.mail();
    assert_eq!(link.len(), 1);
    assert_eq!(link[0].to, "grace@example.org");
    assert!(
        link[0]
            .text()
            .contains("https://pop.example.org/#confirm-email/"),
        "{}",
        link[0].data
    );
    let token = pop.token();
    pop.message("print.done", "done:1").await;
    pop.messages.deliver_due(i64::MAX).await.unwrap();
    assert_eq!(
        pop.smtp.mail().len(),
        1,
        "nothing to an unconfirmed address"
    );
    assert_eq!(
        pop.outcomes().await,
        [(None, Some("the member has no confirmed address".into()))]
    );
    let (_, mine) = pop.send(Method::GET, "/api/me/messages", true, None).await;
    assert_eq!(
        mine["email"],
        json!({ "address": "grace@example.org", "confirmed": false })
    );

    // Not asked again at once: POP can't be made to email anyone over and over.
    assert_eq!(
        pop.give("grace@example.org").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(pop.smtp.mail().len(), 1);

    // A wrong token confirms nothing; the right one, once.
    // Its last character changed: always to another one, since a token
    // that already ends in "0" would make "0" the right one.
    let last = if token.ends_with('0') { '1' } else { '0' };
    let wrong = format!("{}{last}", &token[..63]);
    assert_ne!(wrong, token);
    assert_eq!(
        pop.send(
            Method::POST,
            "/api/messages/confirm",
            true,
            Some(json!({ "token": wrong }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        pop.send(
            Method::POST,
            "/api/messages/confirm",
            true,
            Some(json!({ "token": token }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        pop.send(
            Method::POST,
            "/api/messages/confirm",
            true,
            Some(json!({ "token": token }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "a link works once"
    );
    let (_, mine) = pop.send(Method::GET, "/api/me/messages", true, None).await;
    assert_eq!(mine["email"]["confirmed"], true);

    // She wants no email when her print needs a hand.
    assert_eq!(
        pop.send(
            Method::PUT,
            "/api/me/messages/kinds/print.needs_hand",
            true,
            Some(json!({ "wanted": false }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        pop.send(
            Method::PUT,
            "/api/me/messages/kinds/print.sold",
            true,
            Some(json!({ "wanted": false }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (_, mine) = pop.send(Method::GET, "/api/me/messages", true, None).await;
    assert_eq!(
        mine["kinds"][1],
        json!({ "kind": "print.needs_hand", "label": "Your print needs a hand", "wanted": false })
    );
    pop.message("print.needs_hand", "hand:2").await;
    pop.message("print.done", "done:2").await;
    pop.messages.deliver_due(i64::MAX).await.unwrap();
    let mail = pop.smtp.mail();
    assert_eq!(mail.len(), 2, "the link, and the one kind she wants");
    let done = &mail[1];
    assert_eq!(done.to, "grace@example.org");
    assert!(
        done.text()
            .contains("Subject: About your print: print.done"),
        "{}",
        done.data
    );
    assert!(
        done.text().contains("benchy.gcode on the Voron 2.4."),
        "{}",
        done.data
    );
    // And how to stop them.
    assert!(
        done.text().contains("https://pop.example.org/#you"),
        "{}",
        done.data
    );
    let o = pop.outcomes().await;
    assert_eq!(
        o[1],
        (
            None,
            Some("the member chose not to be emailed this kind".into())
        )
    );
    assert!(o[2].0.is_some() && o[2].1.is_none(), "sent: {o:?}");
    // Changed to another address, it needs confirming again.
    sqlx::query("UPDATE member_emails SET asked_at = 0")
        .execute(&pop.db)
        .await
        .unwrap();
    assert_eq!(pop.give("grace@work.example").await.0, StatusCode::ACCEPTED);
    let (_, mine) = pop.send(Method::GET, "/api/me/messages", true, None).await;
    assert_eq!(
        mine["email"],
        json!({ "address": "grace@work.example", "confirmed": false })
    );
}

#[tokio::test]
async fn a_link_not_followed_within_a_day_confirms_nothing() {
    let pop = pop(false).await;
    pop.give("grace@example.org").await;
    let token = pop.token();
    sqlx::query("UPDATE member_emails SET token_expires_at = ?")
        .bind(users::now())
        .execute(&pop.db)
        .await
        .unwrap();
    assert_eq!(
        pop.send(
            Method::POST,
            "/api/messages/confirm",
            true,
            Some(json!({ "token": token }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_member_who_forgets_their_address_is_emailed_nothing_more() {
    let pop = pop(false).await;
    pop.give("grace@example.org").await;
    let token = pop.token();
    pop.send(
        Method::POST,
        "/api/messages/confirm",
        true,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(
        pop.send(Method::DELETE, "/api/me/messages/email", true, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM member_emails")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(held, 0);
    pop.message("print.done", "done:1").await;
    pop.messages.deliver_due(i64::MAX).await.unwrap();
    assert_eq!(pop.smtp.mail().len(), 1, "only the link, before");
}

#[tokio::test]
async fn a_server_that_cant_take_it_now_is_tried_again_and_one_that_refuses_is_given_up() {
    let pop = pop(false).await;
    pop.give("grace@example.org").await;
    let token = pop.token();
    pop.send(
        Method::POST,
        "/api/messages/confirm",
        true,
        Some(json!({ "token": token })),
    )
    .await;
    pop.smtp
        .answers
        .lock()
        .unwrap()
        .extend(["451 try later", "550 no such mailbox"]);
    pop.message("print.done", "done:1").await;
    let at = users::now();
    assert_eq!(pop.messages.deliver_due(at).await.unwrap(), 0);
    let (attempts, next_at, last_error): (i64, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT attempts, next_at, last_error FROM messages")
            .fetch_one(&pop.db)
            .await
            .unwrap();
    assert_eq!((attempts, next_at), (1, Some(at + 30)));
    assert!(last_error.unwrap().contains("451"));
    // Tried again, and refused for good.
    assert_eq!(pop.messages.deliver_due(at + 30).await.unwrap(), 0);
    let (sent, failed) = &pop.outcomes().await[0];
    assert_eq!(*sent, None);
    assert!(failed.as_deref().unwrap().contains("550"), "{failed:?}");
    assert_eq!(pop.smtp.mail().len(), 1, "only the link");
}

#[tokio::test]
async fn with_cs_s_relaying_pop_sends_no_email_and_keeps_no_address() {
    let pop = pop(true).await;
    let (code, mine) = pop.send(Method::GET, "/api/me/messages", true, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        mine,
        json!({ "via": "relay", "relay": "CS:S", "email": null, "kinds": [] })
    );
    // Asked to keep one, it refuses, and says where to choose instead.
    let (code, body) = pop.give("grace@example.org").await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("choose where in CS:S"),
        "{body}"
    );
    for (method, uri, body) in [
        (
            Method::PUT,
            "/api/me/messages/kinds/print.done",
            Some(json!({ "wanted": false })),
        ),
        (
            Method::POST,
            "/api/messages/confirm",
            Some(json!({ "token": "0".repeat(64) })),
        ),
    ] {
        assert_eq!(
            pop.send(method, uri, true, body).await.0,
            StatusCode::CONFLICT,
            "{uri}"
        );
    }
    // Two oracles: nothing is kept, and nothing reached the mail server.
    let held: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM member_emails) + (SELECT COUNT(*) FROM message_choices)",
    )
    .fetch_one(&pop.db)
    .await
    .unwrap();
    assert_eq!(held, 0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(pop.smtp.mail().is_empty());
}

#[tokio::test]
async fn the_fake_mail_server_keeps_only_what_it_took() {
    // The oracle the tests above lean on, fed a refusal: it must not count
    // a message it refused as delivered.
    let (smtp, port) = Smtp::start().await;
    smtp.answers.lock().unwrap().push_back("550 no");
    let m = mailer(port);
    assert!(m.send("a@example.org", "one", "x".into()).await.is_err());
    assert!(smtp.mail().is_empty());
    m.send("b@example.org", "two", "y".into()).await.unwrap();
    let mail = smtp.mail();
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].to, "b@example.org");
}

#[tokio::test]
async fn a_link_that_couldnt_be_sent_can_be_asked_for_again_at_once() {
    let pop = pop(false).await;
    pop.smtp
        .answers
        .lock()
        .unwrap()
        .push_back("550 no such mailbox");
    let (code, body) = pop.give("grace@example.org").await;
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    assert!(body["error"].as_str().unwrap().contains("550"), "{body}");
    assert!(pop.smtp.mail().is_empty());
    // Nothing was sent, so the minute between links hasn't begun.
    assert_eq!(pop.give("grace@example.org").await.0, StatusCode::ACCEPTED);
    assert_eq!(pop.smtp.mail().len(), 1);
}

#[tokio::test]
async fn only_the_member_whose_address_it_is_confirms_it() {
    let pop = pop(false).await;
    pop.give("grace@example.org").await;
    let token = pop.token();
    // Signed out, the link waits for a sign-in.
    let (code, _) = pop
        .send(
            Method::POST,
            "/api/messages/confirm",
            false,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    // Signed in as someone else, it isn't theirs to confirm.
    let alan = users::create(
        &pop.db,
        NewAccount {
            username: "alan",
            name: "Alan",
            role: Role::Member,
            password: "a long enough password",
        },
        &Actor::command_line(),
    )
    .await
    .unwrap();
    let t = users::start_session(&pop.db, &alan, false).await.unwrap();
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/api/messages/confirm")
        .header(header::COOKIE, format!("pop_session={t}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "token": token }).to_string()))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    let res = pop.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // Still Grace's to confirm.
    let (code, _) = pop
        .send(
            Method::POST,
            "/api/messages/confirm",
            true,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
}
