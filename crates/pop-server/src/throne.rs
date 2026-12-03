//! Throne's webhooks (#83): the space's wishlist on Throne tells POP what
//! members chip in for each request, as Throne documents it
//! (help.throne.com, "How do I set up webhook integration"):
//!
//! - Each delivery is signed with Throne's Ed25519 key: `X-Signature-Ed25519`
//!   (hex, 64 bytes) over `X-Signature-Timestamp` (unix seconds), ".", and
//!   the raw body. It is verified before anything is read of it, by the
//!   route's need ([`crate::access::Need::Throne`]); a timestamp more than
//!   `[throne] tolerance_secs` from now is taken for a replay.
//! - `event_id` names a delivery: a repeat is answered 2xx and changes
//!   nothing.
//! - Throne waits 10 seconds for an answer: each event is recorded first,
//!   then acted on, in one short transaction.
//! - `contribution_purchased` adds its `amount` to the request linked to its
//!   item (#82); `gift_crowdfunded` and `gift_purchased` mark it funded.
//!   Amounts are in cents.
//!
//! Throne names an item and carries no id, so an event matches the request
//! linked to that exact name. One that matches none is kept, for an admin to
//! see (#84).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::Value;

use crate::{AppState, api::ApiError, users::now};

/// The key Throne publishes for its webhooks, as the base64 of its PEM
/// (an Ed25519 SubjectPublicKeyInfo).
pub const THRONE_KEY: &str = "MCowBQYDK2VwAyEAPXbUfxh7XL4SYUVcfhmYMIbxvtR9E9LDd8gPJ1PwSD8=";

/// The DER an Ed25519 SubjectPublicKeyInfo starts with, before its 32 bytes.
const SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// The most a webhook's body may be: Throne's are a few hundred bytes.
pub const MOST_BYTES: usize = 64 * 1024;

/// Throne's key, from PEM, the base64 inside it, or nothing (Throne's own).
pub fn key_from(configured: &str) -> Result<[u8; 32], String> {
    let b64: String = if configured.trim().is_empty() {
        THRONE_KEY.to_owned()
    } else {
        configured
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with("-----"))
            .collect()
    };
    let der = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("is not base64: {e}"))?;
    let raw = der
        .strip_prefix(&SPKI_PREFIX[..])
        .ok_or("is not an Ed25519 public key")?;
    raw.try_into()
        .map_err(|_| "is not an Ed25519 public key".to_owned())
}

/// How POP checks Throne's webhooks.
#[derive(Debug, Clone)]
pub struct Throne {
    pub key: [u8; 32],
    pub tolerance: Duration,
}

impl Throne {
    pub fn from_config(c: &crate::config::Throne) -> Result<Self, String> {
        Ok(Self {
            key: key_from(&c.public_key)?,
            tolerance: Duration::from_secs(c.tolerance_secs),
        })
    }
}

/// Why a delivery isn't Throne's, in words for its log.
#[derive(Debug, PartialEq, Eq)]
pub enum NotThrone {
    NoTimestamp,
    Stale,
    BadSignature,
    TooBig,
}

impl NotThrone {
    fn words(&self) -> &'static str {
        match self {
            Self::NoTimestamp => "X-Signature-Timestamp is missing, or not a number of seconds",
            Self::Stale => "its timestamp is too far from now: a replay, or a clock that is wrong",
            Self::BadSignature => "its signature is not Throne's",
            Self::TooBig => "it is larger than any webhook Throne sends",
        }
    }
}

/// Whether `body`, sent with these headers, is Throne's, at `now`.
pub fn verify(
    throne: &Throne,
    timestamp: Option<&str>,
    signature: Option<&str>,
    body: &[u8],
    now: SystemTime,
) -> Result<(), NotThrone> {
    let t = timestamp.ok_or(NotThrone::NoTimestamp)?;
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(NotThrone::NoTimestamp);
    }
    let at: u64 = t.parse().map_err(|_| NotThrone::NoTimestamp)?;
    let now = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if now.abs_diff(at) > throne.tolerance.as_secs() {
        return Err(NotThrone::Stale);
    }
    // Not 64 bytes is refused by the check itself: an Ed25519 signature is
    // nothing else.
    let sig = hex::decode(signature.unwrap_or("")).map_err(|_| NotThrone::BadSignature)?;
    let mut message = Vec::with_capacity(t.len() + 1 + body.len());
    message.extend_from_slice(t.as_bytes());
    message.push(b'.');
    message.extend_from_slice(body);
    UnparsedPublicKey::new(&ED25519, &throne.key)
        .verify(&message, &sig)
        .map_err(|_| NotThrone::BadSignature)
}

fn said(code: StatusCode, words: impl Into<String>) -> Response {
    (
        code,
        Json(ApiError {
            error: words.into(),
        }),
    )
        .into_response()
}

/// The route's need: a delivery signed by Throne, its body read whole and
/// checked before the handler sees it.
pub async fn signed(state: &AppState, req: Request) -> Result<Request, Response> {
    let Some(throne) = &state.throne else {
        return Err(said(
            StatusCode::NOT_FOUND,
            "POP takes no Throne webhooks: an admin sets [throne] webhook",
        ));
    };
    let (parts, body) = req.into_parts();
    let header = |n: &str| parts.headers.get(n).and_then(|v| v.to_str().ok());
    let bytes = match axum::body::to_bytes(body, MOST_BYTES).await {
        Ok(b) => b,
        Err(_) => {
            tracing::warn!(
                "a Throne webhook was refused: {}",
                NotThrone::TooBig.words()
            );
            return Err(said(
                StatusCode::PAYLOAD_TOO_LARGE,
                NotThrone::TooBig.words(),
            ));
        }
    };
    if let Err(why) = verify(
        throne,
        header("X-Signature-Timestamp"),
        header("X-Signature-Ed25519"),
        &bytes,
        SystemTime::now(),
    ) {
        // Only a short prefix of a signature is ever logged.
        let sig: String = header("X-Signature-Ed25519")
            .unwrap_or("")
            .chars()
            .take(8)
            .collect();
        tracing::warn!("a Throne webhook was refused ({sig}…): {}", why.words());
        return Err(said(StatusCode::UNAUTHORIZED, why.words()));
    }
    Ok(Request::from_parts(parts, Body::from(bytes)))
}

#[derive(Deserialize)]
struct Envelope {
    event_id: String,
    event_type: String,
    #[serde(default)]
    data: Value,
}

/// `POST /api/throne/webhook` (#83): a delivery, already shown to be
/// Throne's. Recorded, then acted on; a repeat changes nothing.
pub async fn receive(State(state): State<AppState>, body: Bytes) -> Response {
    let e: Envelope = match serde_json::from_slice(&body) {
        Ok(e) => e,
        Err(err) => {
            return said(
                StatusCode::BAD_REQUEST,
                format!("not a Throne event: {err}"),
            );
        }
    };
    if e.event_id.is_empty() {
        return said(StatusCode::BAD_REQUEST, "not a Throne event: no event_id");
    }
    let text = |k: &str| e.data.get(k).and_then(Value::as_str).map(str::to_owned);
    let item = text("item_name");
    let currency = text("currency");
    let cents = match e.event_type.as_str() {
        "contribution_purchased" => e.data.get("amount"),
        _ => e.data.get("price"),
    }
    .and_then(Value::as_i64)
    .filter(|c| *c >= 0);
    match take(&state, &e, item, cents, currency, &body).await {
        Ok(true) => Json(serde_json::json!({ "ok": true })).into_response(),
        Ok(false) => Json(serde_json::json!({ "ok": true, "already": true })).into_response(),
        Err(err) => {
            tracing::error!("a Throne event couldn't be recorded: {err}");
            said(StatusCode::SERVICE_UNAVAILABLE, err.to_string())
        }
    }
}

/// Record `e`, and act on it once: false when it was had already.
async fn take(
    state: &AppState,
    e: &Envelope,
    item: Option<String>,
    cents: Option<i64>,
    currency: Option<String>,
    body: &[u8],
) -> Result<bool, sqlx::Error> {
    let at = now();
    let mut tx = state.db.begin().await?;
    let request: Option<i64> = match &item {
        Some(i) => {
            sqlx::query_scalar("SELECT id FROM filament_requests WHERE throne_item = ?")
                .bind(i)
                .fetch_optional(&mut *tx)
                .await?
        }
        None => None,
    };
    let new = sqlx::query(
        "INSERT INTO throne_events (event_id, event_type, item_name, cents, currency, \
         received_at, request_id, body) VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (event_id) DO NOTHING",
    )
    .bind(&e.event_id)
    .bind(&e.event_type)
    .bind(&item)
    .bind(cents)
    .bind(&currency)
    .bind(at)
    .bind(request)
    .bind(String::from_utf8_lossy(body).as_ref())
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !new {
        return Ok(false);
    }
    if let Some(id) = request {
        apply(&mut tx, id, &e.event_type, cents, currency.as_deref(), at).await?;
    }
    tx.commit().await?;
    Ok(true)
}

// ---- events that match no request (#84) ----------------------------------------

fn unavailable(e: sqlx::Error) -> Response {
    said(StatusCode::SERVICE_UNAVAILABLE, e.to_string())
}

/// `GET /api/admin/throne/unmatched` (#84): the events no request took, by
/// item, newest first. Nothing is dropped: they wait here to be linked.
pub async fn unmatched(State(state): State<AppState>) -> Response {
    // Item, how many, their cents, whether any funded it, first, last.
    type Waiting = (Option<String>, i64, i64, i64, i64, i64);
    let rows: Result<Vec<Waiting>, _> = sqlx::query_as(
        "SELECT item_name, count(*), coalesce(sum(cents), 0), \
         max(event_type IN ('gift_crowdfunded', 'gift_purchased')), \
         min(received_at), max(received_at) FROM throne_events WHERE request_id IS NULL \
         GROUP BY item_name ORDER BY max(received_at) DESC, item_name",
    )
    .fetch_all(&state.db)
    .await;
    match rows {
        Ok(rows) => Json(
            rows.into_iter()
                .map(|(item_name, events, cents, funded, first_at, last_at)| {
                    crate::api::UnmatchedItem {
                        item_name,
                        events,
                        cents,
                        funded: funded != 0,
                        first_at,
                        last_at,
                    }
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(e) => unavailable(e),
    }
}

/// `POST /api/admin/throne/unmatched/link` (#84): the events for an item
/// that matched no request are that request's. Its link becomes the item's
/// name, so what comes next matches it (an item renamed on Throne is the
/// usual reason), and every event already here for it is taken, in the
/// order it came, as if it had matched then. Recorded.
pub async fn link_unmatched(
    State(state): State<AppState>,
    axum::Extension(me): axum::Extension<crate::api::User>,
    body: Result<Json<crate::api::LinkUnmatched>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return said(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let done = async {
        let mut tx = state.db.begin().await?;
        let request: Option<(String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT material, color, asked_by, throne_item FROM filament_requests WHERE id = ?",
        )
        .bind(body.request)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((material, color, asked_by, was)) = request else {
            return Ok(Err(said(StatusCode::NOT_FOUND, "There's no such request.")));
        };
        let other: Option<(String, String)> = sqlx::query_as(
            "SELECT color, material FROM filament_requests WHERE throne_item = ? AND id != ?",
        )
        .bind(&body.item_name)
        .bind(body.request)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((c, m)) = other {
            return Ok(Err(said(
                StatusCode::CONFLICT,
                format!("That Throne item is linked to the request for {c} {m} already."),
            )));
        }
        // Its id, kind, cents, currency, and when it came.
        type Waiting = (String, String, Option<i64>, Option<String>, i64);
        let events: Vec<Waiting> = sqlx::query_as(
            "SELECT event_id, event_type, cents, currency, received_at FROM throne_events \
             WHERE request_id IS NULL AND item_name = ? ORDER BY received_at, rowid",
        )
        .bind(&body.item_name)
        .fetch_all(&mut *tx)
        .await?;
        if events.is_empty() {
            return Ok(Err(said(
                StatusCode::NOT_FOUND,
                "No payment waits for that item.",
            )));
        }
        sqlx::query("UPDATE filament_requests SET throne_item = ? WHERE id = ?")
            .bind(&body.item_name)
            .bind(body.request)
            .execute(&mut *tx)
            .await?;
        let mut cents = 0;
        for (event_id, event_type, c, currency, at) in &events {
            apply(
                &mut tx,
                body.request,
                event_type,
                *c,
                currency.as_deref(),
                *at,
            )
            .await?;
            sqlx::query("UPDATE throne_events SET request_id = ? WHERE event_id = ?")
                .bind(body.request)
                .bind(event_id)
                .execute(&mut *tx)
                .await?;
            cents += c.unwrap_or(0);
        }
        let from = match was {
            Some(w) if w != body.item_name => format!(", which was linked to {w:?}"),
            _ => String::new(),
        };
        crate::audit::record(
            &mut tx,
            &crate::audit::Actor::user(me.id, &me.name),
            crate::audit::Event {
                kind: crate::api::AuditKind::RequestLinked,
                printer: None,
                subject: None,
                summary: format!(
                    "{} linked Throne's {:?} to {asked_by}'s request for {color} {material}{from}, \
                     taking {} waiting payment{} ({})",
                    me.name,
                    body.item_name,
                    events.len(),
                    if events.len() == 1 { "" } else { "s" },
                    crate::requests::dollars(cents)
                ),
            },
        )
        .await?;
        tx.commit().await?;
        Ok::<_, sqlx::Error>(Ok(()))
    }
    .await;
    match done {
        Ok(Ok(())) => match crate::requests::list(&state.db, Some(me.id)).await {
            Ok(all) => match all.into_iter().find(|r| r.id == body.request) {
                Some(r) => Json(r).into_response(),
                None => said(StatusCode::NOT_FOUND, "That request was just withdrawn."),
            },
            Err(e) => unavailable(e),
        },
        Ok(Err(refused)) => refused,
        Err(e) => unavailable(e),
    }
}

/// What an event does to its request.
pub async fn apply(
    tx: &mut sqlx::SqliteConnection,
    request: i64,
    event_type: &str,
    cents: Option<i64>,
    currency: Option<&str>,
    at: i64,
) -> Result<(), sqlx::Error> {
    let cents = cents.unwrap_or(0);
    match event_type {
        "contribution_purchased" => {
            sqlx::query(
                "UPDATE filament_requests SET raised_cents = raised_cents + ?, \
                 currency = coalesce(?, currency) WHERE id = ?",
            )
            .bind(cents)
            .bind(currency)
            .bind(request)
            .execute(tx)
            .await?;
        }
        "gift_crowdfunded" | "gift_purchased" => {
            sqlx::query(
                "UPDATE filament_requests SET funded_at = coalesce(funded_at, ?), \
                 raised_cents = max(raised_cents, ?), currency = coalesce(?, currency) \
                 WHERE id = ?",
            )
            .bind(at)
            .bind(cents)
            .bind(currency)
            .bind(request)
            .execute(tx)
            .await?;
        }
        // A kind POP doesn't know: recorded, and nothing done.
        _ => {}
    }
    Ok(())
}
