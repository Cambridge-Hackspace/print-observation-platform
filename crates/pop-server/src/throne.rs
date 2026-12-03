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
