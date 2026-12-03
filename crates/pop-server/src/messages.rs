//! Personal messages to one member about their own print (#70): it's done,
//! it needs a hand, it's their turn in a line.
//!
//! With CS:S, POP hands each to CS:S's notification relay
//! (Cambridge-Hackspace/cooperative-systems-spaces#226), addressed by the
//! member's CS:S id only, and CS:S delivers it however the member chose
//! there. POP never knows where it goes. A message is kept until the relay
//! has it: one the relay could not take is tried again later, each failure
//! logged; one it refused, or a member POP cannot name to it, is given up.
//!
//! Without CS:S, POP emails a member itself, if they gave it their address
//! and confirmed it from the link it sent there, and only the kinds they
//! want ([`Mailer`], and the routes below). With CS:S's relay, POP sends no
//! email and keeps no address: the routes say so and change nothing.
//!
//! Without either, no message is kept or sent. Web push is later work.

use std::{sync::Arc, time::Duration};

use sqlx::SqlitePool;
use tokio::sync::Notify;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor, message::Mailbox,
    transport::smtp::authentication::Credentials,
};

use axum::{
    Extension, Json,
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::{
    AppState,
    api::{ConfirmEmail, MessageKind, MessagesVia, MyEmail, MyMessages, NewEmail, User, WantKind},
    sign_in::{RelayFailed, SignIns},
};

/// The kinds of message POP sends, with the labels members choose by.
pub const KINDS: [(&str, &str); 4] = [
    ("print.done", "Your print is done"),
    ("print.needs_hand", "Your print needs a hand"),
    ("queue.your_turn", "It's your turn on a printer"),
    ("request.arrived", "A color you asked for is on the shelf"),
];

/// How many times a message is handed over before POP gives up on it.
pub const TRIES: i64 = 8;

/// How long after its `n`th failed try (from 1) a message is tried again:
/// 30 seconds, doubling, at most an hour.
pub fn again_after(n: i64) -> i64 {
    (30_i64 << (n - 1).clamp(0, 10)).min(3600)
}

/// One message, as a print or a line makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub user_id: i64,
    pub kind: &'static str,
    pub title: String,
    pub body: Option<String>,
    /// Time-sensitive: CS:S sends it even to a member who hasn't chosen.
    pub high: bool,
    /// The event it tells of, so it is sent once however often it's seen.
    pub dedupe_key: String,
}

/// Where POP hands messages to be delivered.
#[derive(Clone)]
pub struct Messages {
    db: SqlitePool,
    via: Via,
    /// Alerts on members' phones, beside however else messages go.
    push: Option<crate::push::Pusher>,
    /// Where members reach POP, said in each message when known.
    link: Option<String>,
    wake: Arc<Notify>,
}

#[derive(Clone)]
enum Via {
    /// CS:S's relay: the `[[sign_in.providers]]` that is CS:S, by its id.
    Relay {
        sign_ins: SignIns,
        provider: String,
    },
    Email(Mailer),
}

/// POP's own email, through an SMTP server (`[messages.email]`).
#[derive(Clone)]
pub struct Mailer {
    smtp: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    /// For the log: the server.
    host: String,
}

impl Mailer {
    pub fn new(c: &crate::config::Email) -> Result<Self, String> {
        use crate::config::EmailSecurity;
        let builder = match c.security {
            EmailSecurity::Starttls => {
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&c.host)
                    .map_err(|e| e.to_string())?
            }
            EmailSecurity::Tls => {
                AsyncSmtpTransport::<Tokio1Executor>::relay(&c.host).map_err(|e| e.to_string())?
            }
            // Only to this machine (config::validate_messages).
            EmailSecurity::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&c.host),
        };
        let mut builder = builder.port(c.port).timeout(Some(Duration::from_secs(30)));
        if !c.username.is_empty() {
            builder = builder.credentials(Credentials::new(c.username.clone(), c.password.clone()));
        }
        Ok(Self {
            smtp: builder.build(),
            from: c
                .from
                .parse()
                .map_err(|e| format!("messages.email.from: {e}"))?,
            host: c.host.clone(),
        })
    }

    /// Email `to`. A refusal the server says is for good is [`RelayFailed::Never`].
    pub async fn send(&self, to: &str, subject: &str, body: String) -> Result<(), RelayFailed> {
        let to: Mailbox = to
            .parse()
            .map_err(|e| RelayFailed::Never(format!("{to:?} is not an address: {e}")))?;
        let email = lettre::Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(subject)
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(body)
            .map_err(|e| RelayFailed::Never(e.to_string()))?;
        match self.smtp.send(email).await {
            Ok(_) => Ok(()),
            Err(e) if e.is_permanent() => {
                Err(RelayFailed::Never(format!("{} refused it: {e}", self.host)))
            }
            Err(e) => Err(RelayFailed::Again(format!("{}: {e}", self.host))),
        }
    }
}

fn now() -> i64 {
    crate::users::now()
}

/// A message due to be handed over, as kept.
#[derive(Clone, Copy)]
struct Due<'a> {
    id: i64,
    user_id: i64,
    kind: &'a str,
    title: &'a str,
    body: Option<&'a str>,
    urgency: &'a str,
}

/// How handing one over went: `Err` says why it can't be at all (no
/// address to send it to, say); `Ok`, what the relay or server answered.
type Handing = Result<Result<(), RelayFailed>, String>;

fn link(public_url: &str) -> Option<String> {
    (!public_url.is_empty()).then(|| public_url.trim_end_matches('/').to_owned())
}

impl Messages {
    /// Messages through CS:S's relay.
    pub fn new(db: SqlitePool, sign_ins: SignIns, provider: &str, public_url: &str) -> Self {
        Self {
            db,
            via: Via::Relay {
                sign_ins,
                provider: provider.to_owned(),
            },
            link: link(public_url),
            wake: Arc::new(Notify::new()),
            push: None,
        }
    }

    /// Each message also alerts the member's phones that allowed it.
    pub fn with_push(mut self, p: crate::push::Pusher) -> Self {
        self.push = Some(p);
        self
    }

    /// Messages by POP's own email.
    pub fn email(db: SqlitePool, mailer: Mailer, public_url: &str) -> Self {
        Self {
            db,
            via: Via::Email(mailer),
            link: link(public_url),
            wake: Arc::new(Notify::new()),
            push: None,
        }
    }

    /// Where they go, for the log.
    fn through(&self) -> String {
        match &self.via {
            Via::Relay { provider, .. } => format!("{provider}'s relay"),
            Via::Email(m) => format!("email through {}", m.host),
        }
    }

    /// Keep `m` to be handed over. A message for an event already kept is
    /// not kept again.
    pub async fn send(&self, m: Message) -> Result<(), sqlx::Error> {
        let at = now();
        let kept = sqlx::query(
            "INSERT INTO messages (user_id, kind, title, body, urgency, dedupe_key, created_at, next_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT (dedupe_key) DO NOTHING",
        )
        .bind(m.user_id)
        .bind(m.kind)
        .bind(&m.title)
        .bind(&m.body)
        .bind(if m.high { "high" } else { "normal" })
        .bind(&m.dedupe_key)
        .bind(at)
        .bind(at)
        .execute(&self.db)
        .await?;
        if kept.rows_affected() > 0 {
            self.wake.notify_one();
            // Its phones are alerted now, once: a push is best effort.
            if let Some(p) = self.push.clone() {
                let alert = crate::push::Alert {
                    title: m.title.clone(),
                    body: m.body.clone(),
                    url: self
                        .link
                        .clone()
                        .map_or_else(|| "/".to_owned(), |l| format!("{l}/")),
                    tag: m.dedupe_key.clone(),
                };
                let (user, high) = (m.user_id, m.high);
                tokio::spawn(async move {
                    p.push(user, &alert, high).await;
                });
            }
        }
        Ok(())
    }

    /// Tell CS:S which kinds POP sends. By email, there is no one to tell.
    pub async fn declare(&self) -> Result<(), RelayFailed> {
        match &self.via {
            Via::Relay { sign_ins, provider } => sign_ins.declare_kinds(provider, &KINDS).await,
            Via::Email(_) => Ok(()),
        }
    }

    /// Hand over every message due at `at`: how many the relay took.
    pub async fn deliver_due(&self, at: i64) -> Result<usize, sqlx::Error> {
        type Row = (i64, i64, String, String, Option<String>, String, i64);
        let due: Vec<Row> = sqlx::query_as(
            "SELECT id, user_id, kind, title, body, urgency, attempts FROM messages \
             WHERE next_at IS NOT NULL AND next_at <= ? ORDER BY id",
        )
        .bind(at)
        .fetch_all(&self.db)
        .await?;
        let mut taken = 0;
        for (id, user_id, kind, title, body, urgency, attempts) in due {
            let m = Due {
                id,
                user_id,
                kind: &kind,
                title: &title,
                body: body.as_deref(),
                urgency: &urgency,
            };
            let handed = match &self.via {
                Via::Relay { sign_ins, provider } => self.relay(sign_ins, provider, &m).await?,
                Via::Email(mailer) => self.mail(mailer, &m).await?,
            };
            let handed = match handed {
                Ok(h) => h,
                Err(why) => {
                    tracing::info!(
                        "message {id} ({kind}) to member {user_id}: {why}, so it isn't sent"
                    );
                    self.give_up(id, &why).await?;
                    continue;
                }
            };
            match handed {
                Ok(()) => {
                    sqlx::query(
                        "UPDATE messages SET sent_at = ?, next_at = NULL, attempts = attempts + 1 WHERE id = ?",
                    )
                    .bind(at)
                    .bind(id)
                    .execute(&self.db)
                    .await?;
                    taken += 1;
                }
                Err(RelayFailed::Again(e)) => {
                    let n = attempts + 1;
                    if n >= TRIES {
                        tracing::error!(
                            "message {id} ({kind}) to member {user_id}: {e}; given up after {n} tries"
                        );
                        self.give_up(id, &e).await?;
                    } else {
                        let wait = again_after(n);
                        tracing::warn!(
                            "message {id} ({kind}) to member {user_id}: {e}; trying again in {wait} s"
                        );
                        sqlx::query(
                            "UPDATE messages SET attempts = ?, next_at = ?, last_error = ? WHERE id = ?",
                        )
                        .bind(n)
                        .bind(at + wait)
                        .bind(&e)
                        .bind(id)
                        .execute(&self.db)
                        .await?;
                    }
                }
                Err(RelayFailed::Never(e)) => {
                    tracing::error!(
                        "message {id} ({kind}) to member {user_id}: {e}; not tried again"
                    );
                    self.give_up(id, &e).await?;
                }
            }
        }
        Ok(taken)
    }

    /// Hand `m` to CS:S's relay.
    async fn relay(
        &self,
        sign_ins: &SignIns,
        provider: &str,
        m: &Due<'_>,
    ) -> Result<Handing, sqlx::Error> {
        let Due {
            id,
            user_id,
            kind,
            title,
            body,
            urgency,
        } = *m;
        let sub: Option<String> = sqlx::query_scalar(
            "SELECT subject FROM user_identities WHERE provider = ? AND user_id = ? \
             ORDER BY last_sign_in_at DESC LIMIT 1",
        )
        .bind(provider)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?;
        let Some(sub) = sub else {
            return Ok(Err("the member has never signed in with CS:S".to_owned()));
        };
        let mut body_json = serde_json::json!({
            "kind": kind,
            "title": title,
            "urgency": urgency,
            // The relay sends a repeated key nothing more, so a message
            // it took but whose answer was lost is not sent twice.
            "dedupe_key": format!("pop-message-{id}"),
        });
        if let Some(b) = body {
            body_json["body"] = b.into();
        }
        if let Some(l) = &self.link {
            body_json["link"] = l.clone().into();
        }
        Ok(Ok(sign_ins.notify(provider, &sub, &body_json).await))
    }

    /// Email `m` to its member, at their confirmed address, if they want
    /// its kind.
    async fn mail(&self, mailer: &Mailer, m: &Due<'_>) -> Result<Handing, sqlx::Error> {
        let Due {
            user_id,
            kind,
            title,
            body,
            ..
        } = *m;
        let address: Option<String> = sqlx::query_scalar(
            "SELECT address FROM member_emails WHERE user_id = ? AND confirmed_at IS NOT NULL",
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?;
        let Some(address) = address else {
            return Ok(Err("the member has no confirmed address".to_owned()));
        };
        let wanted: Option<i64> =
            sqlx::query_scalar("SELECT wanted FROM message_choices WHERE user_id = ? AND kind = ?")
                .bind(user_id)
                .bind(kind)
                .fetch_optional(&self.db)
                .await?;
        if wanted == Some(0) {
            return Ok(Err(
                "the member chose not to be emailed this kind".to_owned()
            ));
        }
        Ok(Ok(mailer
            .send(&address, title, self.email_body(body))
            .await))
    }

    /// A message's words, and how to stop them.
    fn email_body(&self, body: Option<&str>) -> String {
        let mut out = String::new();
        if let Some(b) = body {
            out.push_str(b);
            out.push_str("\n\n");
        }
        match &self.link {
            Some(l) => out.push_str(&format!(
                "POP: {l}\n\nYou get these because you gave POP your address. Choose which, or stop them, under You in POP: {l}/#you\n"
            )),
            None => out.push_str(
                "You get these because you gave POP your address. Choose which, or stop them, under You in POP.\n",
            ),
        }
        out
    }

    async fn give_up(&self, id: i64, why: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE messages SET next_at = NULL, failed = ?, last_error = ?, attempts = attempts + 1 WHERE id = ?",
        )
        .bind(why)
        .bind(why)
        .bind(id)
        .execute(&self.db)
        .await
        .map(|_| ())
    }

    /// When the next message is due, if one is.
    async fn next_due(&self) -> Option<i64> {
        sqlx::query_scalar("SELECT MIN(next_at) FROM messages WHERE next_at IS NOT NULL")
            .fetch_one(&self.db)
            .await
            .ok()
            .flatten()
    }
}

/// Declare POP's kinds to CS:S, then hand over each message as it falls due,
/// for as long as POP runs.
pub fn spawn(m: Messages) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut wait = 30;
        while let Err(e) = m.declare().await {
            // Refused is POP's or CS:S's to fix (the scope not given, say);
            // either way, messages wait until it is.
            match &e {
                RelayFailed::Never(_) => tracing::error!(
                    "telling {} which messages POP sends: {e}; trying again in {wait} s",
                    m.through()
                ),
                RelayFailed::Again(_) => tracing::warn!(
                    "telling {} which messages POP sends: {e}; trying again in {wait} s",
                    m.through()
                ),
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            wait = (wait * 2).min(3600);
        }
        tracing::info!("messages to members go by {}", m.through());
        loop {
            if let Err(e) = m.deliver_due(now()).await {
                tracing::error!("handing messages to {}: {e}", m.through());
            }
            let sleep = match m.next_due().await {
                Some(at) => Duration::from_secs(u64::try_from(at - now()).unwrap_or(0).max(1)),
                None => Duration::from_secs(3600),
            };
            tokio::select! {
                () = m.wake.notified() => {}
                () = tokio::time::sleep(sleep) => {}
            }
        }
    })
}

// ---- a member's own messages, by email (#70) --------------------------------

/// How long a link to confirm an address stays good.
pub const CONFIRM_FOR: i64 = 24 * 3600;
/// How soon a member may have POP send another link.
pub const ASK_AGAIN_AFTER: i64 = 60;

fn refuse(code: StatusCode, why: impl Into<String>) -> Response {
    (code, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn unavailable(e: sqlx::Error) -> Response {
    refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string())
}

fn via(state: &AppState) -> MessagesVia {
    match (&state.email, &state.messages) {
        (Some(_), _) => MessagesVia::Email,
        (None, Some(_)) => MessagesVia::Relay,
        (None, None) => MessagesVia::None,
    }
}

fn sha256(token: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(token.as_bytes()))
}

/// `GET /api/me/messages`: how the member's messages reach them.
pub async fn mine(State(state): State<AppState>, Extension(me): Extension<User>) -> Response {
    let via = via(&state);
    if via != MessagesVia::Email {
        return Json(MyMessages {
            via,
            relay: (via == MessagesVia::Relay)
                .then(|| state.messages.clone())
                .flatten(),
            email: None,
            kinds: Vec::new(),
        })
        .into_response();
    }
    let read = async {
        let email: Option<(String, Option<i64>)> =
            sqlx::query_as("SELECT address, confirmed_at FROM member_emails WHERE user_id = ?")
                .bind(me.id)
                .fetch_optional(&state.db)
                .await?;
        let chosen: Vec<(String, i64)> =
            sqlx::query_as("SELECT kind, wanted FROM message_choices WHERE user_id = ?")
                .bind(me.id)
                .fetch_all(&state.db)
                .await?;
        Ok::<_, sqlx::Error>((email, chosen))
    };
    match read.await {
        Ok((email, chosen)) => Json(MyMessages {
            via,
            relay: None,
            email: email.map(|(address, at)| MyEmail {
                address,
                confirmed: at.is_some(),
            }),
            kinds: KINDS
                .iter()
                .map(|(kind, label)| MessageKind {
                    kind: (*kind).to_owned(),
                    label: (*label).to_owned(),
                    wanted: chosen
                        .iter()
                        .find(|(k, _)| k == kind)
                        .is_none_or(|(_, w)| *w != 0),
                })
                .collect(),
        })
        .into_response(),
        Err(e) => unavailable(e),
    }
}

/// Refused unless POP emails members itself: with CS:S's relay, it keeps no
/// address.
fn email_only(state: &AppState) -> Result<&Mailer, String> {
    match (&state.email, &state.messages) {
        (Some(m), _) => Ok(m),
        (None, Some(relay)) => Err(format!(
            "{relay} sends your messages: choose where in {relay}. POP keeps no address."
        )),
        (None, None) => Err("POP doesn't send personal messages here.".to_owned()),
    }
}

/// `PUT /api/me/messages/email`: the member's address, unconfirmed until
/// they follow the link POP sends it.
pub async fn set_email(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    body: Result<Json<NewEmail>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let mailer = match email_only(&state) {
        Ok(m) => m.clone(),
        Err(why) => return refuse(StatusCode::CONFLICT, why),
    };
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let address = body.address.trim().to_owned();
    if address.len() > 254 || address.parse::<lettre::Address>().is_err() {
        return refuse(
            StatusCode::BAD_REQUEST,
            format!("{address:?} isn't an email address."),
        );
    }
    let Some(link) = state.public_url.clone() else {
        return refuse(
            StatusCode::CONFLICT,
            "POP has no address of its own to link to.",
        );
    };
    let at = now();
    let token = hex::encode(rand::random::<[u8; 32]>());
    // One link a minute at most, so POP can't be made to email anyone over
    // and over.
    let asked = sqlx::query(
        "INSERT INTO member_emails (user_id, address, confirmed_at, token_sha256, token_expires_at, asked_at) \
         VALUES (?1, ?2, NULL, ?3, ?4, ?5) \
         ON CONFLICT (user_id) DO UPDATE SET address = ?2, confirmed_at = NULL, token_sha256 = ?3, \
           token_expires_at = ?4, asked_at = ?5 \
         WHERE member_emails.asked_at <= ?6",
    )
    .bind(me.id)
    .bind(&address)
    .bind(sha256(&token))
    .bind(at + CONFIRM_FOR)
    .bind(at)
    .bind(at - ASK_AGAIN_AFTER)
    .execute(&state.db)
    .await;
    match asked {
        Ok(r) if r.rows_affected() == 0 => {
            return refuse(
                StatusCode::TOO_MANY_REQUESTS,
                "POP sent you a link a moment ago. Wait a minute before asking for another.",
            );
        }
        Ok(_) => {}
        Err(e) => return unavailable(e),
    }
    let body = format!(
        "{name}, you asked POP to email you about your prints.\n\n\
         To say this is your address, open this link within a day:\n\
         {link}/#confirm-email/{token}\n\n\
         If you didn't ask, ignore this: POP sends nothing more until the link is opened.\n",
        name = me.name,
        link = link.trim_end_matches('/'),
    );
    match mailer
        .send(&address, "Confirm your email for POP", body)
        .await
    {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(e) => {
            tracing::warn!(
                "emailing member {}'s link to confirm their address: {e}",
                me.id
            );
            // Asked again at once, then: nothing was sent.
            let _ = sqlx::query("UPDATE member_emails SET asked_at = 0 WHERE user_id = ?")
                .bind(me.id)
                .execute(&state.db)
                .await;
            refuse(
                StatusCode::BAD_GATEWAY,
                format!("POP couldn't send the link: {e}"),
            )
        }
    }
}

/// `DELETE /api/me/messages/email`: forget the member's address. Nothing
/// more is emailed.
pub async fn drop_email(State(state): State<AppState>, Extension(me): Extension<User>) -> Response {
    match sqlx::query("DELETE FROM member_emails WHERE user_id = ?")
        .bind(me.id)
        .execute(&state.db)
        .await
    {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => unavailable(e),
    }
}

/// `POST /api/messages/confirm`: the link POP emailed was followed, by the
/// member signed in whose address it is.
pub async fn confirm(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    body: Result<Json<ConfirmEmail>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if let Err(why) = email_only(&state) {
        return refuse(StatusCode::CONFLICT, why);
    }
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    match sqlx::query(
        "UPDATE member_emails SET confirmed_at = ?1, token_sha256 = NULL, token_expires_at = NULL \
         WHERE token_sha256 = ?2 AND token_expires_at > ?1 AND user_id = ?3",
    )
    .bind(now())
    .bind(sha256(body.token.trim()))
    .bind(me.id)
    .execute(&state.db)
    .await
    {
        Ok(r) if r.rows_affected() == 1 => StatusCode::NO_CONTENT.into_response(),
        Ok(_) => refuse(
            StatusCode::NOT_FOUND,
            "That link has expired or been used. Ask POP for another under You.",
        ),
        Err(e) => unavailable(e),
    }
}

/// `PUT /api/me/messages/kinds/{kind}`: whether the member wants that kind
/// by email.
pub async fn want(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    UrlPath(kind): UrlPath<String>,
    body: Result<Json<WantKind>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if let Err(why) = email_only(&state) {
        return refuse(StatusCode::CONFLICT, why);
    }
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    if !KINDS.iter().any(|(k, _)| *k == kind) {
        return refuse(
            StatusCode::NOT_FOUND,
            format!("POP sends no message of the kind {kind:?}."),
        );
    }
    match sqlx::query(
        "INSERT INTO message_choices (user_id, kind, wanted) VALUES (?, ?, ?) \
         ON CONFLICT (user_id, kind) DO UPDATE SET wanted = excluded.wanted",
    )
    .bind(me.id)
    .bind(&kind)
    .bind(body.wanted)
    .execute(&state.db)
    .await
    {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => unavailable(e),
    }
}
