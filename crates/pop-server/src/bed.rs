//! What is on each printer's bed (#36).
//!
//! Printers report a print done, and some go back to idle on their own, but
//! none can see their bed. So POP says a print is on the bed from when it
//! sees it begin until someone says the bed is cleared (#47), whatever the
//! printer says meanwhile.
//!
//! - A print running (printing or paused) is on the bed.
//! - A print the printer says is done, or stopped for a hand, is on the bed,
//!   unless it is the very print last cleared: Moonraker and Bambu printers
//!   go on saying the last print is done until the next one starts, and a
//!   cleared bed must stay cleared.
//! - A new print begun on a bed POP thought taken replaces what POP thought
//!   was there: someone cleared it without saying.
//!
//! A printer POP has never seen print has a clear bed. That is the one
//! guess, and the only other one would stop every first print.

use std::{collections::BTreeMap, sync::Arc};

use pop_printers::{Job, PrinterState, PrinterStatus};
use sqlx::SqlitePool;
use tokio::sync::{Mutex, Notify};

use crate::{
    api::{AuditKind, OnBed},
    audit::{self, Actor, Event},
    users::now,
};

#[derive(Debug, Clone, PartialEq)]
struct Bed {
    job: Option<Job>,
    since: i64,
    cleared_at: Option<i64>,
}

impl Bed {
    fn on_bed(&self) -> Option<OnBed> {
        self.cleared_at.is_none().then(|| OnBed {
            job: self.job.clone(),
            since: self.since,
        })
    }
}

fn name(job: Option<&Job>) -> Option<&str> {
    job.map(|j| j.name.as_str())
}

/// What POP thinks is on each bed, kept in the database.
#[derive(Clone)]
pub struct Beds {
    db: SqlitePool,
    beds: Arc<Mutex<Option<BTreeMap<String, Bed>>>>,
    /// Told when a bed is cleared, so the screens are sent it.
    pub cleared: Arc<Notify>,
}

type Row = (String, Option<String>, Option<String>, i64, Option<i64>);

impl Beds {
    pub fn new(db: SqlitePool) -> Self {
        Self {
            db,
            beds: Arc::new(Mutex::new(None)),
            cleared: Arc::new(Notify::new()),
        }
    }

    async fn loaded(
        &self,
    ) -> Result<tokio::sync::MutexGuard<'_, Option<BTreeMap<String, Bed>>>, sqlx::Error> {
        let mut beds = self.beds.lock().await;
        if beds.is_none() {
            let rows: Vec<Row> = sqlx::query_as(
                "SELECT bam_id, job_name, job_owner, since, cleared_at FROM printer_beds",
            )
            .fetch_all(&self.db)
            .await?;
            *beds = Some(
                rows.into_iter()
                    .map(|(id, job_name, owner, since, cleared_at)| {
                        let job = job_name.map(|name| Job { name, owner });
                        (
                            id,
                            Bed {
                                job,
                                since,
                                cleared_at,
                            },
                        )
                    })
                    .collect(),
            );
        }
        Ok(beds)
    }

    /// What is on each bed that is not clear, by printer.
    pub async fn on_beds(&self) -> Result<BTreeMap<String, OnBed>, sqlx::Error> {
        let beds = self.loaded().await?;
        Ok(beds
            .iter()
            .flatten()
            .filter_map(|(id, b)| b.on_bed().map(|o| (id.clone(), o)))
            .collect())
    }

    /// What is on printer `id`'s bed, if anything.
    pub async fn on_bed(&self, id: &str) -> Result<Option<OnBed>, sqlx::Error> {
        Ok(self.on_beds().await?.remove(id))
    }

    /// Take what printer `id` reports into account. True if what is on its
    /// bed changed.
    pub async fn observe(&self, id: &str, state: &PrinterState) -> Result<bool, sqlx::Error> {
        let mut guard = self.loaded().await?;
        let beds = guard.as_mut().expect("loaded");
        let job = state.job.as_ref();
        let running = matches!(
            state.status,
            PrinterStatus::Printing | PrinterStatus::Paused
        );
        let finished = matches!(state.status, PrinterStatus::Done)
            || (state.status == PrinterStatus::NeedsHand && job.is_some());
        // The same print, now known to be someone's (#45): the runner can
        // see a print start before it has read whose POP sent.
        if let (Some(b), Some(j)) = (beds.get_mut(id), job)
            && b.cleared_at.is_none()
            && let Some(had) = b.job.as_mut()
            && had.name == j.name
            && had.owner.is_none()
            && j.owner.is_some()
        {
            sqlx::query("UPDATE printer_beds SET job_owner = ? WHERE bam_id = ?")
                .bind(&j.owner)
                .bind(id)
                .execute(&self.db)
                .await?;
            had.owner = j.owner.clone();
            return Ok(true);
        }
        let now_on = match beds.get(id) {
            // Taken: only a new print begun changes it.
            Some(b) if b.cleared_at.is_none() => running && name(job) != name(b.job.as_ref()),
            // Cleared: a print begun, or one finished that is not the one
            // cleared.
            Some(b) => running || (finished && name(job) != name(b.job.as_ref())),
            None => running || finished,
        };
        if !now_on {
            return Ok(false);
        }
        let bed = Bed {
            job: job.cloned(),
            since: now(),
            cleared_at: None,
        };
        sqlx::query(
            "INSERT INTO printer_beds (bam_id, job_name, job_owner, since, cleared_at, cleared_by) \
             VALUES (?, ?, ?, ?, NULL, NULL) \
             ON CONFLICT (bam_id) DO UPDATE SET job_name = excluded.job_name, \
             job_owner = excluded.job_owner, since = excluded.since, cleared_at = NULL, \
             cleared_by = NULL",
        )
        .bind(id)
        .bind(bed.job.as_ref().map(|j| &j.name))
        .bind(bed.job.as_ref().and_then(|j| j.owner.as_ref()))
        .bind(bed.since)
        .execute(&self.db)
        .await?;
        beds.insert(id.to_owned(), bed);
        Ok(true)
    }

    /// Printer `id`'s bed is cleared, `by` says: what was on it, if anything
    /// was. Audited, naming the printer as `printer`.
    pub async fn clear(
        &self,
        id: &str,
        printer: &str,
        by: &Actor,
    ) -> Result<Option<OnBed>, sqlx::Error> {
        let mut guard = self.loaded().await?;
        let beds = guard.as_mut().expect("loaded");
        let Some(was) = beds.get(id).and_then(Bed::on_bed) else {
            return Ok(None);
        };
        let at = now();
        let who = by.name.clone().unwrap_or_else(|| "someone".to_owned());
        let mut tx = self.db.begin().await?;
        sqlx::query("UPDATE printer_beds SET cleared_at = ?, cleared_by = ? WHERE bam_id = ?")
            .bind(at)
            .bind(&who)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        audit::record(
            &mut tx,
            by,
            Event {
                kind: AuditKind::BedCleared,
                printer: Some(id),
                subject: None,
                summary: match &was.job {
                    Some(j) => format!("{who} cleared {printer}'s bed of {:?}", j.name),
                    None => format!("{who} cleared {printer}'s bed"),
                },
            },
        )
        .await?;
        tx.commit().await?;
        if let Some(b) = beds.get_mut(id) {
            b.cleared_at = Some(at);
        }
        drop(guard);
        self.cleared.notify_one();
        Ok(Some(was))
    }
}

fn refuse(code: axum::http::StatusCode, msg: impl Into<String>) -> axum::response::Response {
    use axum::response::IntoResponse;
    (code, axum::Json(crate::api::ApiError { error: msg.into() })).into_response()
}

/// `POST /api/printers/{bam_id}/bed-cleared` (#47): "I've cleared the bed",
/// at the kiosk, by a member or, as `[kiosk] bed_cleared_by` says, an admin.
pub async fn cleared(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    axum::Extension(me): axum::Extension<crate::api::User>,
    axum::extract::Path(bam_id): axum::extract::Path<String>,
) -> axum::response::Response {
    use axum::{http::StatusCode, response::IntoResponse};
    if crate::settings::kiosk(&state.db, &state.kiosk)
        .await
        .bed_cleared_by
        == crate::config::BedClearedBy::Admin
        && me.role != crate::api::Role::Admin
    {
        return refuse(
            StatusCode::FORBIDDEN,
            "Here, only an admin can say a bed is cleared. Ask one to check it.",
        );
    }
    let printer = state
        .tower
        .borrow()
        .iter()
        .find(|p| p.id == bam_id)
        .cloned();
    let Some(printer) = printer else {
        return refuse(
            StatusCode::NOT_FOUND,
            "There's no such printer on the tower.",
        );
    };
    if matches!(
        printer.state.status,
        PrinterStatus::Printing | PrinterStatus::Paused
    ) {
        return refuse(
            StatusCode::CONFLICT,
            format!(
                "{} is printing: its bed has that print on it.",
                printer.name
            ),
        );
    }
    match state
        .beds
        .clear(&bam_id, &printer.name, &Actor::user(me.id, &me.name))
        .await
    {
        Ok(Some(_)) => StatusCode::NO_CONTENT.into_response(),
        Ok(None) => refuse(
            StatusCode::CONFLICT,
            format!("{}'s bed is clear already.", printer.name),
        ),
        Err(e) => refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}
