//! Sending a print to a printer (#45), at the kiosk: run the checks, send the
//! file to the printer and start it, and record who sent what, where and
//! when.
//!
//! In order, so that nothing is left half-done:
//!
//! 1. The print is the member's own, waiting; the printer is on the tower,
//!    free, and POP can send it a print.
//! 2. The checks (#43, #44): one that blocks stops it; one that warns stops
//!    it until the member says to carry on, which is then audited.
//! 3. The print is held for its send, so it goes once.
//! 4. The printer is sent the file and starts it (pop_printers::Sender): the
//!    `.gcode.3mf` whole to a printer that takes one, its plate's G-code to
//!    any other. The driver never has the file before this moment.
//! 5. Sent, the send is recorded and audited, and the print leaves the
//!    waiting list. Not sent, the print is let go, still waiting, and the
//!    printer is as it was (the sender takes back what it uploaded).

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use pop_printers::{PrintFile, PrinterStatus, SendError};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    AppState,
    api::{AuditKind, CheckVerdict, PrintFormat, User},
    audit::{self, Actor, Event},
    prints::{self, SENDING_FOR},
    users::now,
};

/// `POST /api/prints/{id}/send`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct SendPrint {
    /// The printer's BAM! id.
    pub printer: String,
    /// Which plate, for a print with more than one; the first otherwise.
    #[serde(default)]
    pub plate: Option<u32>,
    /// The member has seen what the checks warn of, and carries on.
    #[serde(default)]
    pub carry_on: bool,
    /// The spool on the printer, by its BAM! id (#78): what the print is
    /// taken from, where POP reads filament.
    #[serde(default)]
    pub spool: Option<String>,
}

/// Why a print was not sent: in words for the member, with the checks when
/// they are why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SendRefused {
    pub error: String,
    pub checks: Option<CheckVerdict>,
    /// When the spool hasn't enough on it (#78).
    pub short: Option<crate::api::FilamentShort>,
}

/// A print sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Sent {
    /// The printer's BAM! id, and its name.
    pub printer: String,
    pub printer_name: String,
    /// As the printer was given it.
    pub sent_as: String,
}

fn refuse(code: StatusCode, error: impl Into<String>, checks: Option<CheckVerdict>) -> Response {
    (
        code,
        Json(SendRefused {
            error: error.into(),
            checks,
            short: None,
        }),
    )
        .into_response()
}

fn refuse_spool(r: crate::filament::SpoolRefused) -> Response {
    (
        r.code,
        Json(SendRefused {
            error: r.words,
            checks: None,
            short: r.short,
        }),
    )
        .into_response()
}

/// The name a printer is given for `filename`'s plate `plate`: a G-code
/// sent from an archive is the archive's name, as G-code.
fn sent_as(filename: &str, format: PrintFormat, whole: bool, plate: u32, plates: usize) -> String {
    let name = filename.replace(['/', '\\'], "_");
    match format {
        PrintFormat::Gcode | PrintFormat::Bgcode => name,
        PrintFormat::Gcode3mf if whole => name,
        PrintFormat::Gcode3mf => {
            let stem = &name[..name.len() - ".gcode.3mf".len()];
            if plates > 1 {
                format!("{stem}-plate{plate}.gcode")
            } else {
                format!("{stem}.gcode")
            }
        }
    }
}

/// A temporary G-code, deleted when dropped.
struct Temp(std::path::PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `POST /api/prints/{id}/send` (#45): at the kiosk, a member's own print to
/// a free printer on the tower.
pub async fn send(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<String>,
    body: Result<Json<SendPrint>, JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text(), None),
    };
    let unavailable = |e: sqlx::Error| refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string(), None);
    let Some(files_dir) = state.files_dir.clone() else {
        return refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "this POP keeps no files",
            None,
        );
    };

    // 1. The print, and the printer.
    let print = match prints::visible(&state.db, &me, &id).await {
        Ok(Some(p)) if p.owner.id == me.id && p.expired_at.is_none() => p,
        Ok(_) => {
            return refuse(
                StatusCode::NOT_FOUND,
                "you have no such print waiting",
                None,
            );
        }
        Err(e) => return unavailable(e),
    };
    let printer = state
        .tower
        .borrow()
        .iter()
        .find(|p| p.id == body.printer)
        .cloned();
    let Some(printer) = printer else {
        return refuse(
            StatusCode::NOT_FOUND,
            "There's no such printer on the tower.",
            None,
        );
    };
    let busy = match printer.state.status {
        PrinterStatus::Idle | PrinterStatus::Done => None,
        PrinterStatus::Printing | PrinterStatus::Paused => Some("is printing"),
        PrinterStatus::NeedsHand => Some("needs a hand"),
        PrinterStatus::Offline => Some("is offline"),
    };
    if let Some(why) = busy {
        return refuse(
            StatusCode::CONFLICT,
            format!("The {} {why}, so it can't take a print now.", printer.name),
            None,
        );
    }
    // Held for someone's turn (#46): theirs to send to, until it runs out.
    match state.lines.holder(&printer.id, now()).await {
        Ok(Some(h)) if h.user_id != me.id => {
            let who = crate::notices::first_name(&h.name)
                .unwrap_or(&h.name)
                .to_owned();
            return refuse(
                StatusCode::CONFLICT,
                format!(
                    "The {} is held for {who}, whose turn it is. Join its line to be next.",
                    printer.name
                ),
                None,
            );
        }
        Ok(_) => {}
        Err(e) => return unavailable(e),
    }
    let Some(sender) = state.senders.sender(&printer.id) else {
        return refuse(
            StatusCode::CONFLICT,
            format!("POP can't send prints to the {} yet.", printer.name),
            None,
        );
    };
    let plate = match body.plate {
        Some(i) => print.plates.iter().find(|p| p.index == i),
        None => print.plates.first(),
    };
    let Some(plate) = plate.map(|p| p.index) else {
        return refuse(StatusCode::NOT_FOUND, "that print has no such plate", None);
    };

    // Binary G-code only to a printer that prints it (#206): no converting.
    if print.format == PrintFormat::Bgcode && !sender.takes_bgcode() {
        return refuse(
            StatusCode::CONFLICT,
            format!(
                "The {} prints text G-code, and this is binary G-code (.bgcode). Slice it again with binary G-code off, or send it to a Prusa printer.",
                printer.name
            ),
            None,
        );
    }

    // A Bambu printer is sent a sliced .gcode.3mf, whole (#32): POP has no
    // way to start plain G-code on it.
    if sender.takes_3mf() && print.format != PrintFormat::Gcode3mf {
        return refuse(
            StatusCode::CONFLICT,
            format!(
                "The {} is a Bambu printer, and POP sends it only a sliced .gcode.3mf. Export the plate from Bambu Studio or OrcaSlicer as a .gcode.3mf and send that.",
                printer.name
            ),
            None,
        );
    }

    // 2. The checks.
    let verdict = match crate::checks::for_print(&state, &me, &id, &printer.id, Some(plate)).await {
        Ok(Some(v)) => v,
        Ok(None) => {
            return refuse(
                StatusCode::NOT_FOUND,
                "you have no such print waiting",
                None,
            );
        }
        Err(e) => return unavailable(e),
    };
    if verdict.blocked {
        let why = verdict
            .results
            .iter()
            .find(|r| !r.passed && r.mode == crate::api::CheckMode::Block)
            .map(|r| r.reason.clone())
            .unwrap_or_default();
        return refuse(StatusCode::CONFLICT, why, Some(verdict));
    }
    if verdict.warned && !body.carry_on {
        return refuse(
            StatusCode::CONFLICT,
            "POP has a warning about this print: read it, and say whether to carry on.",
            Some(verdict),
        );
    }

    // The spool it is taken from (#78), named and of its material.
    let needs = print
        .plates
        .iter()
        .find(|p| p.index == plate)
        .map(crate::checks::needs)
        .unwrap_or_default();
    let spool = match crate::filament::spool_for_send(
        state.filament.as_ref(),
        body.spool.as_deref(),
        &printer.name,
        &needs,
    ) {
        Ok(s) => s,
        Err(r) => return refuse_spool(r),
    };

    // 3. Held for its send.
    let at = now();
    let held = sqlx::query(
        "UPDATE prints SET sending_at = ? WHERE id = ? AND expired_at IS NULL \
         AND (sending_at IS NULL OR sending_at < ?)",
    )
    .bind(at)
    .bind(&id)
    .bind(at - SENDING_FOR)
    .execute(&state.db)
    .await;
    match held {
        Ok(r) if r.rows_affected() == 1 => {}
        Ok(_) => {
            return refuse(
                StatusCode::CONFLICT,
                "That print is being sent already.",
                None,
            );
        }
        Err(e) => return unavailable(e),
    }
    let let_go = || async {
        let _ = sqlx::query("UPDATE prints SET sending_at = NULL WHERE id = ?")
            .bind(&id)
            .execute(&state.db)
            .await;
    };

    // Taken from the spool in BAM! before the printer is told, so two
    // prints sent at once can't both take its last (#78).
    let needed: i64 = needs.iter().map(|(_, g)| g).sum();
    let taken = match (&spool, state.filament.as_ref()) {
        (Some(s), Some(source)) => match crate::filament::take(source, s, needed).await {
            Ok(t) => Some(t),
            Err(r) => {
                let_go().await;
                return refuse_spool(r);
            }
        },
        _ => None,
    };
    let give_back = || async {
        if let (Some(s), Some(source), Some(t)) = (&spool, state.filament.as_ref(), taken) {
            crate::filament::give_back(source, s, t).await;
        }
    };

    // 4. Sent, and started.
    let whole = sender.takes_3mf() || print.format != PrintFormat::Gcode3mf;
    let name = sent_as(
        &print.filename,
        print.format,
        whole,
        plate,
        print.plates.len(),
    );
    let stored = prints::file_of(&files_dir, &id);
    let (path, _temp) = if whole {
        (stored, None)
    } else {
        let temp = prints::uploads_dir(&files_dir).join(format!("{id}.plate-{plate}.gcode"));
        let out = temp.clone();
        let limit = print.bytes.saturating_mul(16).max(1 << 20);
        let made = tokio::task::spawn_blocking(move || -> Result<(), String> {
            std::fs::create_dir_all(out.parent().expect("under uploads/"))
                .map_err(|e| e.to_string())?;
            let mut w =
                std::io::BufWriter::new(std::fs::File::create(&out).map_err(|e| e.to_string())?);
            let mut failed = None;
            pop_gcode::extract_plate(
                std::fs::File::open(&stored).map_err(|e| e.to_string())?,
                plate,
                limit,
                |b| {
                    if failed.is_none()
                        && let Err(e) = std::io::Write::write_all(&mut w, b)
                    {
                        failed = Some(e.to_string());
                    }
                },
            )
            .map_err(|e| e.to_string())?;
            if let Some(e) = failed {
                return Err(e);
            }
            std::io::Write::flush(&mut w).map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let temp = Temp(temp);
        if let Err(e) = made {
            give_back().await;
            let_go().await;
            return refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("POP couldn't take the plate's G-code out of the file: {e}"),
                None,
            );
        }
        (temp.0.clone(), Some(temp))
    };
    let sent = sender
        .send(PrintFile {
            path,
            name: name.clone(),
            plate,
        })
        .await;
    // The name the printer gave it, which its job is reported by.
    let name = match sent {
        Ok(n) => n,
        Err(e) => {
            give_back().await;
            let_go().await;
            let code = match e {
                SendError::Refused(_) => StatusCode::CONFLICT,
                SendError::Unreachable(_) => StatusCode::BAD_GATEWAY,
            };
            return refuse(code, e.to_string(), None);
        }
    };

    // What it weighs, as its file says (#88): its total, or its filaments'.
    let grams = print
        .plates
        .iter()
        .find(|p| p.index == plate)
        .and_then(|p| {
            p.total_grams.or_else(|| {
                let known: Vec<f64> = p.filaments.iter().filter_map(|f| f.grams).collect();
                (!known.is_empty()).then(|| known.iter().sum())
            })
        });

    // 5. Recorded, and off the waiting list.
    let recorded = async {
        let sha256: String = sqlx::query_scalar("SELECT sha256 FROM prints WHERE id = ?")
            .bind(&id)
            .fetch_one(&state.db)
            .await?;
        let mut tx = state.db.begin().await?;
        let send = sqlx::query(
            "INSERT INTO sends (user_id, owner_name, printer, printer_name, filename, sent_as, \
             plate, sha256, sent_at, past_warnings, grams, tell_me, spool, spool_grams, \
             spool_owed) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, \
                     (SELECT tell_me FROM prints WHERE id = ?), ?, ?, ?)",
        )
        .bind(me.id)
        .bind(&me.name)
        .bind(&printer.id)
        .bind(&printer.name)
        .bind(&print.filename)
        .bind(&name)
        .bind(plate)
        .bind(&sha256)
        .bind(at)
        .bind(verdict.warned)
        .bind(grams)
        .bind(&print.id)
        .bind(spool.as_ref().map(|s| &s.id))
        .bind(taken.map(|t| t.grams()))
        .bind(matches!(taken, Some(crate::filament::Taken::Owed(_))))
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
        audit::record(
            &mut tx,
            &Actor::user(me.id, &me.name),
            Event {
                kind: AuditKind::PrintSent,
                printer: Some(&printer.id),
                subject: Some((me.id, &me.name)),
                summary: format!(
                    "{} sent {:?} to the {}",
                    me.name, print.filename, printer.name
                ),
            },
        )
        .await?;
        if let Err(crate::checks::CarryOnError::Database(e)) =
            crate::checks::carried_on(&mut tx, &me, &printer.name, &print.filename, &verdict).await
        {
            return Err(e);
        }
        if let Some(s) = &spool {
            crate::filament::remember(&mut tx, &printer.id, &s.id, at).await?;
        }
        sqlx::query("DELETE FROM prints WHERE id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        // Their turn, if it was, is taken (#46).
        sqlx::query("DELETE FROM printer_lines WHERE printer = ? AND user_id = ?")
            .bind(&printer.id)
            .bind(me.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok::<i64, sqlx::Error>(send)
    }
    .await;
    match recorded {
        Ok(send) => {
            // The plate's drawing goes with the send, to be shown as it
            // prints (#95); the print's other files go.
            crate::drawings::keep(
                &files_dir,
                &prints::drawing_of(&files_dir, &id, plate),
                send,
            )
            .await;
            prints::remove_files(&files_dir, &id, &print.plates).await;
        }
        // The printer is printing it; only the record is missing, and the
        // print stays held, so it is not sent twice.
        Err(e) => tracing::error!(
            "{} is printing {name:?} for {}, but the send could not be recorded: {e}",
            printer.name,
            me.name
        ),
    }
    state.sent.notify_one();
    state.lines.changed.notify_one();
    Json(Sent {
        printer: printer.id,
        printer_name: printer.name,
        sent_as: name,
    })
    .into_response()
}

/// The last print POP sent each printer, by printer: the name it was given
/// and its owner's, for naming whose print a printer is on (#45).
pub async fn owners(
    db: &sqlx::SqlitePool,
) -> Result<std::collections::BTreeMap<String, (String, String)>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT s.printer, s.sent_as, s.owner_name FROM sends s \
         WHERE s.id = (SELECT MAX(id) FROM sends WHERE printer = s.printer)",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(p, n, o)| (p, (n, o))).collect())
}

/// Printer `printer` stopped for a hand on `job` (#88): if that is the print
/// POP last sent it, the send is marked so.
pub async fn needed_hand(
    db: &sqlx::SqlitePool,
    printer: &str,
    job: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE sends SET needed_hand = 1 WHERE needed_hand = 0 AND sent_as = ? \
         AND id = (SELECT MAX(id) FROM sends WHERE printer = ?)",
    )
    .bind(job)
    .bind(printer)
    .execute(db)
    .await
    .map(|_| ())
}

/// Prints started through POP, those that needed a hand, and the grams their
/// files said they would use, sent at or after `since`.
pub async fn numbers(
    db: &sqlx::SqlitePool,
    since: i64,
) -> Result<crate::api::Numbers, sqlx::Error> {
    let (started, needed_hand, grams): (i64, i64, Option<f64>) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(needed_hand), 0), SUM(grams) FROM sends WHERE sent_at >= ?",
    )
    .bind(since)
    .fetch_one(db)
    .await?;
    Ok(crate::api::Numbers {
        started,
        needed_hand,
        grams: grams.unwrap_or(0.0),
    })
}

/// Which day and week, from the desk: its local midnight today, and six
/// days before, as Unix times. The desk knows the space's clock; the server
/// keeps none.
#[derive(Debug, Deserialize)]
pub struct NumbersSince {
    today: i64,
    week: i64,
}

/// `GET /api/admin/numbers?today=&week=` (#88).
pub async fn today(
    State(state): State<AppState>,
    axum::extract::Query(since): axum::extract::Query<NumbersSince>,
) -> Response {
    let both = async {
        Ok::<_, sqlx::Error>(crate::api::TodaysNumbers {
            today: numbers(&state.db, since.today).await?,
            week: numbers(&state.db, since.week).await?,
        })
    }
    .await;
    match both {
        Ok(n) => Json(n).into_response(),
        Err(e) => refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string(), None),
    }
}

/// `state` with its print's owner named, when POP sent it that print.
pub fn with_owner(
    mut state: pop_printers::PrinterState,
    sent: Option<&(String, String)>,
) -> pop_printers::PrinterState {
    if let (Some(job), Some((name, owner))) = (state.job.as_mut(), sent)
        && job.owner.is_none()
        && job.name == *name
    {
        job.owner = Some(owner.clone());
    }
    state
}

/// The printers on the tower that are on a print `user` sent (#51):
/// printing it, paused, stopped for a hand, or done with it on the bed.
pub async fn printing_for(
    state: &AppState,
    user: i64,
) -> Result<Vec<crate::api::TowerPrinter>, sqlx::Error> {
    // The last print each printer was sent, if it was theirs.
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT s.printer, s.sent_as FROM sends s \
         WHERE s.id = (SELECT MAX(id) FROM sends WHERE printer = s.printer) AND s.user_id = ?",
    )
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    let printers = state.tower.borrow().clone();
    Ok(printers
        .into_iter()
        .filter(|p| {
            rows.iter().any(|(id, name)| {
                *id == p.id
                    && p.state.job.as_ref().is_some_and(|j| j.name == *name)
                    && !matches!(p.state.status, PrinterStatus::Idle | PrinterStatus::Offline)
            })
        })
        .collect())
}

/// `GET /api/me/printing` (#51): the signed-in member's prints running now,
/// as the tower shows each printer.
pub async fn mine(State(state): State<AppState>, Extension(me): Extension<User>) -> Response {
    match printing_for(&state, me.id).await {
        Ok(p) => Json(p).into_response(),
        Err(e) => refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printer_is_given_a_name_it_can_print() {
        use PrintFormat::*;
        assert_eq!(
            sent_as("bracket.gcode", Gcode, false, 1, 1),
            "bracket.gcode"
        );
        assert_eq!(sent_as("a/b\\c.gcode", Gcode, true, 1, 1), "a_b_c.gcode");
        assert_eq!(
            sent_as("plate.gcode.3mf", Gcode3mf, true, 2, 3),
            "plate.gcode.3mf"
        );
        assert_eq!(
            sent_as("plate.gcode.3mf", Gcode3mf, false, 1, 1),
            "plate.gcode"
        );
        assert_eq!(
            sent_as("plate.gcode.3mf", Gcode3mf, false, 2, 3),
            "plate-plate2.gcode"
        );
    }
}
