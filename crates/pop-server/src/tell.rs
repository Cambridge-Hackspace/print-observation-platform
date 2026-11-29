//! "Tell me when it's done" (#62): a member who asked is sent a personal
//! message (#70) when the print POP sent for them is done, or stops for a
//! hand. Once each, for each send: a print that needs a hand twice is told
//! of the first time, and the group chat (#68) still hears each.

use sqlx::SqlitePool;
use tokio::{sync::watch, task::JoinHandle};

use crate::{
    api::TowerPrinter,
    messages::{Message, Messages},
};
use pop_printers::PrinterStatus;

/// The message for `p`, sent `filename`, if it has one to send now.
pub fn message(p: &TowerPrinter, user_id: i64, send: i64, filename: &str) -> Option<Message> {
    match p.state.status {
        PrinterStatus::Done => Some(Message {
            user_id,
            kind: "print.done",
            title: "Your print is done".into(),
            body: Some(format!(
                "{filename} is done on the {}: it's on the bed for you.",
                p.name
            )),
            high: false,
            dedupe_key: format!("done:{send}"),
        }),
        PrinterStatus::NeedsHand => {
            let how = if p.state.held {
                "is paused"
            } else {
                "has stopped"
            };
            let why = p
                .state
                .error
                .as_ref()
                .map(|e| format!(": {}", crate::notices::mid_sentence(&e.words)))
                .unwrap_or_default();
            Some(Message {
                user_id,
                kind: "print.needs_hand",
                title: "Your print needs a hand".into(),
                body: Some(format!("{filename} on the {} {how}{why}.", p.name)),
                high: true,
                dedupe_key: format!("hand:{send}"),
            })
        }
        _ => None,
    }
}

/// The send printer `p` is on now, if its owner asked to be told:
/// (send, owner, filename).
async fn asked(
    db: &SqlitePool,
    p: &TowerPrinter,
) -> Result<Option<(i64, i64, String)>, sqlx::Error> {
    let Some(job) = &p.state.job else {
        return Ok(None);
    };
    sqlx::query_as(
        "SELECT id, user_id, filename FROM sends \
         WHERE id = (SELECT MAX(id) FROM sends WHERE printer = ?) \
           AND sent_as = ? AND tell_me = 1 AND user_id IS NOT NULL",
    )
    .bind(&p.id)
    .bind(&job.name)
    .fetch_optional(db)
    .await
}

/// Follow the tower, and keep each message as its print gets to it.
pub fn spawn(
    mut tower: watch::Receiver<Vec<TowerPrinter>>,
    db: SqlitePool,
    messages: Messages,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let printers = tower.borrow_and_update().clone();
            for p in &printers {
                if !matches!(
                    p.state.status,
                    PrinterStatus::Done | PrinterStatus::NeedsHand
                ) {
                    continue;
                }
                let found = match asked(&db, p).await {
                    Ok(f) => f,
                    Err(e) => {
                        tracing::error!("whose print {} is on: {e}", p.id);
                        continue;
                    }
                };
                // Kept once for each event, however often it is seen.
                if let Some(m) = found.and_then(|(send, user, file)| message(p, user, send, &file))
                    && let Err(e) = messages.send(m).await
                {
                    tracing::error!("keeping a message about {}: {e}", p.id);
                }
            }
            if tower.changed().await.is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pop_printers::{Job, PrinterError, PrinterState};

    fn printer(status: PrinterStatus, held: bool, error: Option<&str>) -> TowerPrinter {
        let mut state = PrinterState::offline();
        state.status = status;
        state.held = held;
        state.job = Some(Job {
            name: "plate.gcode".into(),
            owner: None,
        });
        state.error = error.map(PrinterError::raw);
        TowerPrinter {
            id: "voron".into(),
            name: "Voron 2.4".into(),
            state,
            watched: true,
            materials: vec![],
            training: None,
            camera: false,
            on_bed: None,
            line: None,
            drawing: None,
        }
    }

    #[test]
    fn each_says_what_happened_to_whose_print() {
        let body = |s, held, e| {
            message(&printer(s, held, e), 7, 3, "benchy.gcode").map(|m| m.body.unwrap())
        };
        assert_eq!(
            body(
                PrinterStatus::NeedsHand,
                true,
                Some("The filament ran out.")
            )
            .as_deref(),
            Some("benchy.gcode on the Voron 2.4 is paused: the filament ran out.")
        );
        assert_eq!(
            body(PrinterStatus::NeedsHand, false, None).as_deref(),
            Some("benchy.gcode on the Voron 2.4 has stopped.")
        );
        let done = message(
            &printer(PrinterStatus::Done, false, None),
            7,
            3,
            "benchy.gcode",
        )
        .unwrap();
        assert_eq!(
            (done.user_id, done.kind, done.high, done.dedupe_key.as_str()),
            (7, "print.done", false, "done:3")
        );
        let hand = message(&printer(PrinterStatus::NeedsHand, false, None), 7, 3, "b").unwrap();
        assert_eq!(
            (hand.kind, hand.high, hand.dedupe_key.as_str()),
            ("print.needs_hand", true, "hand:3")
        );
        for s in [
            PrinterStatus::Idle,
            PrinterStatus::Printing,
            PrinterStatus::Paused,
            PrinterStatus::Offline,
        ] {
            assert_eq!(message(&printer(s, false, None), 7, 3, "b"), None, "{s:?}");
        }
    }
}
