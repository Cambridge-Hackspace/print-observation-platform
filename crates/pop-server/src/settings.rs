//! Admin settings (#89): the kiosk's timings and who may clear a bed, set on
//! the desk over what the configuration file says, and what each adapter is.
//!
//! A setting set on the desk is kept in `settings` and wins over the file's;
//! taken away, the file's applies again. Each is read where it is used, so a
//! change is in effect at once. Each change is audited.
//!
//! The checks have their own section (#43); sign-in providers, card
//! readers, training's source and the group chat are set where they are
//! (their sections, or the file). This says, for each, what it is now.

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use ts_rs::TS;

use crate::{
    AppState,
    api::{ApiError, AuditKind, User},
    audit::{self, Actor, Event},
    config::{BedClearedBy, Kiosk, TrainingSource},
};

/// The kiosk settings the desk can set, by their key in `settings`.
const KEYS: [&str; 3] = [
    "kiosk.idle_secs",
    "kiosk.turn_hold_secs",
    "kiosk.bed_cleared_by",
];

/// The kiosk's settings in effect: the desk's over `file`.
pub async fn kiosk(db: &SqlitePool, file: &Kiosk) -> Kiosk {
    let rows: Vec<(String, String)> =
        match sqlx::query_as("SELECT key, value FROM settings WHERE key LIKE 'kiosk.%'")
            .fetch_all(db)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::error!("reading the desk's settings: {e}");
                Vec::new()
            }
        };
    let mut k = file.clone();
    for (key, value) in rows {
        match key.as_str() {
            "kiosk.idle_secs" => {
                if let Ok(v) = value.parse() {
                    k.idle_secs = v;
                }
            }
            "kiosk.turn_hold_secs" => {
                if let Ok(v) = value.parse() {
                    k.turn_hold_secs = v;
                }
            }
            "kiosk.bed_cleared_by" => match value.as_str() {
                "member" => k.bed_cleared_by = BedClearedBy::Member,
                "admin" => k.bed_cleared_by = BedClearedBy::Admin,
                _ => {}
            },
            _ => {}
        }
    }
    k
}

/// One setting: what it is now, and whether the desk set it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Setting {
    pub value: String,
    /// Set on the desk; otherwise the configuration file's.
    pub on_desk: bool,
}

/// `GET /api/admin/settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminSettings {
    /// How long a kiosk session lasts left alone, in seconds (15 to 3600).
    pub idle_secs: Setting,
    /// How long a free printer is held for the first in its line, in
    /// seconds (60 to 3600).
    pub turn_hold_secs: Setting,
    /// Who may say a bed is cleared: `member` or `admin`.
    pub bed_cleared_by: Setting,
    pub adapters: Adapters,
}

/// What each adapter is (#89), set where it is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Adapters {
    /// Printers from BAM!.
    pub bam: bool,
    /// Cameras through go2rtc.
    pub go2rtc: bool,
    /// Sign-in providers, by name.
    pub sign_in: Vec<String>,
    /// Card taps at kiosks' readers, through CS:S.
    pub cards: bool,
    /// Where training comes from: `local` or `css`.
    pub training: String,
    /// Whether the group chat's webhook is set.
    pub group_chat: bool,
    /// Feedback filed as GitHub issues.
    pub feedback: bool,
    /// Personal messages to members, through this sign-in provider's relay
    /// (#70), by its name.
    pub messages: Option<String>,
}

/// `PUT /api/admin/settings/{key}`: a kiosk setting, or with a null value,
/// the file's again.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewSetting {
    pub value: Option<String>,
}

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(ApiError { error: msg.into() })).into_response()
}

fn bed(b: BedClearedBy) -> String {
    match b {
        BedClearedBy::Member => "member".into(),
        BedClearedBy::Admin => "admin".into(),
    }
}

/// `GET /api/admin/settings`.
pub async fn list(State(state): State<AppState>) -> Response {
    let on_desk: Vec<String> =
        match sqlx::query_scalar("SELECT key FROM settings WHERE key LIKE 'kiosk.%'")
            .fetch_all(&state.db)
            .await
        {
            Ok(k) => k,
            Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
        };
    let k = kiosk(&state.db, &state.kiosk).await;
    let set = |key: &str, value: String| Setting {
        value,
        on_desk: on_desk.iter().any(|d| d == key),
    };
    let group_chat = state
        .secrets
        .setting(&state.db, crate::notify::WEBHOOK)
        .await
        .ok()
        .flatten()
        .is_some();
    Json(AdminSettings {
        idle_secs: set("kiosk.idle_secs", k.idle_secs.to_string()),
        turn_hold_secs: set("kiosk.turn_hold_secs", k.turn_hold_secs.to_string()),
        bed_cleared_by: set("kiosk.bed_cleared_by", bed(k.bed_cleared_by)),
        adapters: Adapters {
            bam: state.bam.is_some(),
            go2rtc: state.go2rtc.is_some(),
            sign_in: state
                .sign_ins
                .as_ref()
                .map(|s| s.names())
                .unwrap_or_default(),
            cards: state.card_sign_ins.is_some(),
            training: match state.training.source {
                TrainingSource::Local => "local".into(),
                TrainingSource::Css => "css".into(),
            },
            group_chat,
            feedback: state.feedback.is_some(),
            messages: state.messages.clone(),
        },
    })
    .into_response()
}

/// A kiosk setting's value, checked as the configuration file checks it.
fn checked(key: &str, value: &str) -> Result<String, String> {
    let secs = |lo: u32, hi: u32, what: &str| match value.trim().parse::<u32>() {
        Ok(n) if (lo..=hi).contains(&n) => Ok(n.to_string()),
        _ => Err(format!("{what}: a number of seconds, {lo} to {hi}")),
    };
    match key {
        "kiosk.idle_secs" => secs(15, 3600, "How long a kiosk session lasts left alone"),
        "kiosk.turn_hold_secs" => secs(60, 3600, "How long a printer is held for its line"),
        "kiosk.bed_cleared_by" => match value.trim() {
            v @ ("member" | "admin") => Ok(v.to_owned()),
            _ => Err("Who may say a bed is cleared: member or admin".into()),
        },
        _ => unreachable!("a known key"),
    }
}

/// `PUT /api/admin/settings/{key}`.
pub async fn set(
    State(state): State<AppState>,
    Extension(admin): Extension<User>,
    Path(key): Path<String>,
    body: Result<Json<NewSetting>, JsonRejection>,
) -> Response {
    let Some(key) = KEYS.iter().find(|k| **k == key).copied() else {
        return error(
            StatusCode::NOT_FOUND,
            format!(
                "there is no setting {key:?}: the settings are {}",
                KEYS.join(", ")
            ),
        );
    };
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let value = match body.value.as_deref().map(|v| checked(key, v)) {
        Some(Ok(v)) => Some(v),
        Some(Err(why)) => return error(StatusCode::BAD_REQUEST, why),
        None => None,
    };
    let done = async {
        let mut tx = state.db.begin().await?;
        let summary = match &value {
            Some(v) => {
                sqlx::query(
                    "INSERT INTO settings (key, value) VALUES (?, ?) \
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                )
                .bind(key)
                .bind(v)
                .execute(&mut *tx)
                .await?;
                format!("{} set {key} to {v}", admin.name)
            }
            None => {
                sqlx::query("DELETE FROM settings WHERE key = ?")
                    .bind(key)
                    .execute(&mut *tx)
                    .await?;
                format!("{} set {key} back to the configuration file's", admin.name)
            }
        };
        audit::record(
            &mut tx,
            &Actor::user(admin.id, &admin.name),
            Event {
                kind: AuditKind::SettingChanged,
                printer: None,
                subject: None,
                summary,
            },
        )
        .await?;
        tx.commit().await
    }
    .await;
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}
