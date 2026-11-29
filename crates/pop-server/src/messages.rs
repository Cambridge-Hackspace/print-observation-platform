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
//! Without a relay, no message is kept or sent. Email from POP itself and
//! web push are later work.

use std::{sync::Arc, time::Duration};

use sqlx::SqlitePool;
use tokio::sync::Notify;

use crate::sign_in::{RelayFailed, SignIns};

/// The kinds of message POP sends, with the labels members choose by.
pub const KINDS: [(&str, &str); 3] = [
    ("print.done", "Your print is done"),
    ("print.needs_hand", "Your print needs a hand"),
    ("queue.your_turn", "It's your turn on a printer"),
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

/// The relay POP hands messages to.
#[derive(Clone)]
pub struct Messages {
    db: SqlitePool,
    sign_ins: SignIns,
    /// The `[[sign_in.providers]]` that is CS:S, by its id.
    provider: String,
    /// Where members reach POP, said in each message when known.
    link: Option<String>,
    wake: Arc<Notify>,
}

fn now() -> i64 {
    crate::users::now()
}

impl Messages {
    pub fn new(db: SqlitePool, sign_ins: SignIns, provider: &str, public_url: &str) -> Self {
        Self {
            db,
            sign_ins,
            provider: provider.to_owned(),
            link: (!public_url.is_empty()).then(|| public_url.trim_end_matches('/').to_owned()),
            wake: Arc::new(Notify::new()),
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
        }
        Ok(())
    }

    /// Tell CS:S which kinds POP sends.
    pub async fn declare(&self) -> Result<(), RelayFailed> {
        self.sign_ins.declare_kinds(&self.provider, &KINDS).await
    }

    /// Hand over every message due at `at`: how many the relay took.
    pub async fn deliver_due(&self, at: i64) -> Result<usize, sqlx::Error> {
        type Due = (i64, i64, String, String, Option<String>, String, i64);
        let due: Vec<Due> = sqlx::query_as(
            "SELECT id, user_id, kind, title, body, urgency, attempts FROM messages \
             WHERE next_at IS NOT NULL AND next_at <= ? ORDER BY id",
        )
        .bind(at)
        .fetch_all(&self.db)
        .await?;
        let mut taken = 0;
        for (id, user_id, kind, title, body, urgency, attempts) in due {
            let sub: Option<String> = sqlx::query_scalar(
                "SELECT subject FROM user_identities WHERE provider = ? AND user_id = ? \
                 ORDER BY last_sign_in_at DESC LIMIT 1",
            )
            .bind(&self.provider)
            .bind(user_id)
            .fetch_optional(&self.db)
            .await?;
            let Some(sub) = sub else {
                tracing::info!(
                    "message {id} ({kind}): member {user_id} has never signed in with {}, so it can't be sent",
                    self.provider
                );
                self.give_up(id, "the member has never signed in with CS:S")
                    .await?;
                continue;
            };
            let mut body_json = serde_json::json!({
                "kind": kind,
                "title": title,
                "urgency": urgency,
                // The relay sends a repeated key nothing more, so a message
                // it took but whose answer was lost is not sent twice.
                "dedupe_key": format!("pop-message-{id}"),
            });
            if let Some(b) = &body {
                body_json["body"] = b.clone().into();
            }
            if let Some(l) = &self.link {
                body_json["link"] = l.clone().into();
            }
            match self.sign_ins.notify(&self.provider, &sub, &body_json).await {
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
                    m.provider
                ),
                RelayFailed::Again(_) => tracing::warn!(
                    "telling {} which messages POP sends: {e}; trying again in {wait} s",
                    m.provider
                ),
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            wait = (wait * 2).min(3600);
        }
        tracing::info!("messages to members go through {}'s relay", m.provider);
        loop {
            if let Err(e) = m.deliver_due(now()).await {
                tracing::error!("handing messages to {}: {e}", m.provider);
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
