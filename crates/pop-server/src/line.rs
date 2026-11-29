//! Waiting in line for a busy printer (#46).
//!
//! A member joins a busy printer's line, from the kiosk or a phone. When the
//! printer is free (idle, its bed clear), the first in line has their turn:
//! the group is told, and the printer is held for them for
//! `[kiosk] turn_hold_secs`, while no one else may send it a print (#45).
//! They send their print, or leave the line, or their time runs out; then
//! the next in line has theirs.
//!
//! Whose turn it is goes to screens as a print's owner does: named only as
//! [`crate::events`] lets each screen see.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use sqlx::SqlitePool;
use tokio::sync::{Notify, watch};

use crate::{
    AppState,
    api::{ApiError, Line, TowerPrinter, Turn, User},
    users::now,
};

/// How often turns are looked at, beside each change on the tower.
pub const LOOK_EVERY: Duration = Duration::from_secs(5);

/// One place in a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub user_id: i64,
    pub name: String,
    pub turn_until: Option<i64>,
}

/// Every printer's line, as kept in the database.
#[derive(Clone)]
pub struct Lines {
    db: SqlitePool,
    /// Told when a line changes, so the screens are sent it.
    pub changed: Arc<Notify>,
}

/// A turn just given: to whom, and until when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub user_id: i64,
    pub name: String,
    pub until: i64,
}

/// Whether a printer can take a print now: idle or done, and its bed clear.
pub fn free(p: &TowerPrinter) -> bool {
    use pop_printers::PrinterStatus::{Done, Idle};
    matches!(p.state.status, Idle | Done) && p.on_bed.is_none()
}

impl Lines {
    pub fn new(db: SqlitePool) -> Self {
        Self {
            db,
            changed: Arc::new(Notify::new()),
        }
    }

    /// Every line with anyone in it, by printer, first first.
    pub async fn all(&self) -> Result<BTreeMap<String, Vec<Place>>, sqlx::Error> {
        let rows: Vec<(String, i64, String, Option<i64>)> = sqlx::query_as(
            "SELECT l.printer, l.user_id, u.name, l.turn_until FROM printer_lines l \
             JOIN users u ON u.id = l.user_id ORDER BY l.printer, l.id",
        )
        .fetch_all(&self.db)
        .await?;
        let mut out: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        for (printer, user_id, name, turn_until) in rows {
            out.entry(printer).or_default().push(Place {
                user_id,
                name,
                turn_until,
            });
        }
        Ok(out)
    }

    /// As the screens show it: how many wait, and whose turn it is.
    pub async fn shown(&self) -> Result<BTreeMap<String, Line>, sqlx::Error> {
        Ok(self
            .all()
            .await?
            .into_iter()
            .map(|(printer, places)| {
                let turn = places.first().and_then(|p| {
                    p.turn_until.map(|until| Turn {
                        owner: p.name.clone(),
                        until,
                    })
                });
                let waiting = places.len() - usize::from(turn.is_some());
                (
                    printer,
                    Line {
                        waiting: waiting as u32,
                        turn,
                    },
                )
            })
            .collect())
    }

    /// Whose turn printer `printer` is held for at `at`, if anyone's.
    pub async fn holder(&self, printer: &str, at: i64) -> Result<Option<Place>, sqlx::Error> {
        Ok(self
            .all()
            .await?
            .remove(printer)
            .and_then(|l| l.into_iter().next())
            .filter(|p| p.turn_until.is_some_and(|u| u >= at)))
    }

    /// `user` joins `printer`'s line: their place in it, from 1. Already in
    /// it, their place as it is.
    pub async fn join(&self, printer: &str, user: i64) -> Result<usize, sqlx::Error> {
        sqlx::query(
            "INSERT INTO printer_lines (printer, user_id, joined_at) VALUES (?, ?, ?) \
             ON CONFLICT (printer, user_id) DO NOTHING",
        )
        .bind(printer)
        .bind(user)
        .bind(now())
        .execute(&self.db)
        .await?;
        self.changed.notify_one();
        let line = self.all().await?.remove(printer).unwrap_or_default();
        Ok(line
            .iter()
            .position(|p| p.user_id == user)
            .map_or(0, |i| i + 1))
    }

    /// `user` leaves `printer`'s line: whether they were in it.
    pub async fn leave(&self, printer: &str, user: i64) -> Result<bool, sqlx::Error> {
        let gone = sqlx::query("DELETE FROM printer_lines WHERE printer = ? AND user_id = ?")
            .bind(printer)
            .bind(user)
            .execute(&self.db)
            .await?
            .rows_affected()
            > 0;
        if gone {
            self.changed.notify_one();
        }
        Ok(gone)
    }

    /// Move every line on at `at`: a turn run out is over, and a free printer
    /// with no one's turn gives the first in line theirs, for `hold` seconds.
    /// Who has a turn now, by printer.
    pub async fn advance(
        &self,
        printers: &[TowerPrinter],
        at: i64,
        hold: i64,
    ) -> Result<Vec<(String, Given)>, sqlx::Error> {
        let over = sqlx::query("DELETE FROM printer_lines WHERE turn_until < ?")
            .bind(at)
            .execute(&self.db)
            .await?
            .rows_affected();
        let mut given = Vec::new();
        for (printer, places) in self.all().await? {
            let Some(first) = places.first() else {
                continue;
            };
            let free = printers.iter().any(|p| p.id == printer && free(p));
            if first.turn_until.is_none() && free {
                sqlx::query(
                    "UPDATE printer_lines SET turn_until = ? WHERE printer = ? AND user_id = ? \
                     AND turn_until IS NULL",
                )
                .bind(at + hold)
                .bind(&printer)
                .bind(first.user_id)
                .execute(&self.db)
                .await?;
                given.push((
                    printer,
                    Given {
                        user_id: first.user_id,
                        name: first.name.clone(),
                        until: at + hold,
                    },
                ));
            }
        }
        if over > 0 || !given.is_empty() {
            self.changed.notify_one();
        }
        Ok(given)
    }
}

/// Follow the tower, moving lines on as printers free up and turns run out,
/// and telling the group whose turn it is.
pub fn spawn(
    lines: Lines,
    mut tower: watch::Receiver<Vec<TowerPrinter>>,
    notifier: crate::notify::Notifier,
    file: crate::config::Kiosk,
    messages: Option<crate::messages::Messages>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let printers = tower.borrow_and_update().clone();
            // As the desk sets it now, over the file's (#89).
            let hold_secs = crate::settings::kiosk(&lines.db, &file)
                .await
                .turn_hold_secs;
            match lines.advance(&printers, now(), i64::from(hold_secs)).await {
                Ok(given) => {
                    for (printer, turn) in given {
                        let name = printers
                            .iter()
                            .find(|p| p.id == printer)
                            .map_or("a printer", |p| p.name.as_str());
                        let held = crate::notices::minutes(hold_secs);
                        let first = crate::notices::first_name(&turn.name).unwrap_or(&turn.name);
                        // To them alone (#70), then the group.
                        if let Some(m) = &messages
                            && let Err(e) = m
                                .send(crate::messages::Message {
                                    user_id: turn.user_id,
                                    kind: "queue.your_turn",
                                    title: format!("It's your turn on the {name}"),
                                    body: Some(format!("It's held for you for {held}.")),
                                    high: true,
                                    dedupe_key: format!(
                                        "turn:{printer}:{}:{}",
                                        turn.user_id, turn.until
                                    ),
                                })
                                .await
                        {
                            tracing::error!("keeping {}'s turn message: {e}", turn.name);
                        }
                        // Said once the message is kept, so a test that sees the
                        // group told finds it.
                        notifier.post(format!(
                            "{first}, it's your turn on the {name}: it's held for you for {held}."
                        ));
                    }
                }
                Err(e) => tracing::warn!("moving the lines on: {e}"),
            }
            tokio::select! {
                changed = tower.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
    })
}

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(ApiError { error: msg.into() })).into_response()
}

/// `POST /api/printers/{bam_id}/line`: join a busy printer's line.
pub async fn join(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(printer): Path<String>,
) -> Response {
    let p = state
        .tower
        .borrow()
        .iter()
        .find(|p| p.id == printer)
        .cloned();
    let Some(p) = p else {
        return error(
            StatusCode::NOT_FOUND,
            "There's no such printer on the tower.",
        );
    };
    let line = match state.lines.all().await {
        Ok(mut l) => l.remove(&printer).unwrap_or_default(),
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    };
    if free(&p) && line.is_empty() {
        return error(
            StatusCode::CONFLICT,
            format!("The {} is free: send your print to it now.", p.name),
        );
    }
    match state.lines.join(&printer, me.id).await {
        Ok(place) => Json(serde_json::json!({ "place": place })).into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `DELETE /api/printers/{bam_id}/line`: leave it.
pub async fn leave(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(printer): Path<String>,
) -> Response {
    match state.lines.leave(&printer, me.id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, "You're not in that printer's line."),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}
