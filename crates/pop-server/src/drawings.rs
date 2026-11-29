//! The drawing of a print as it builds (#95): kept with each send, served to
//! the screens, and where on it each printer is.
//!
//! A print's drawing is read once, as it arrives (crate::prints), and goes
//! with its send. The screens fetch it whole, once a print
//! (`GET /api/printers/{bam_id}/drawing`), and the live updates say how far
//! along it the printer is ([`DrawingNow`], on each tower printer).
//!
//! How far, by what the printer says:
//!
//! - Klipper, OctoPrint and POP's own USB host say how far into the file
//!   they are: that names the layer and how far along it, to the move.
//! - A Bambu printer says its layer: that layer, and how far along it
//!   reckoned by time, from how long the layer before took. Approximate.
//! - One that says only how far through the whole print it is: as far into
//!   the file. Approximate.
//!
//! A printer that says it is printing while its place in the file has not
//! moved for [`STALE_AFTER`] is shown stopped: its drawing does not carry on
//! as if all were well. A printer that says no place in its file can't be
//! caught so, and one that stops reporting at all reads offline.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    extract::{Path as UrlPath, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use pop_gcode::drawing::{Drawing, Limits};
use pop_printers::{PrinterState, PrinterStatus};

use crate::{AppState, api::DrawingNow};

/// Where sends' drawings are kept, under the files directory.
pub const DRAWINGS_DIR: &str = "drawings";

/// How long a printer may say it is printing while its place in the file
/// stands still before its drawing is shown stopped.
pub const STALE_AFTER: Duration = Duration::from_secs(90);

pub fn of_send(files_dir: &Path, send: i64) -> PathBuf {
    files_dir.join(DRAWINGS_DIR).join(send.to_string())
}

/// Keep the plate's drawing at `from`, if it has one, as send `send`'s.
pub async fn keep(files_dir: &Path, from: &Path, send: i64) {
    if !tokio::fs::try_exists(from).await.unwrap_or(false) {
        return;
    }
    let to = of_send(files_dir, send);
    let moved = async {
        tokio::fs::create_dir_all(files_dir.join(DRAWINGS_DIR)).await?;
        tokio::fs::rename(from, &to).await
    };
    if let Err(e) = moved.await {
        // The print is printing; it is only shown without its drawing.
        tracing::error!("keeping send {send}'s drawing: {e}");
    }
}

/// The last print POP sent each printer: its send, and the name the printer
/// gave it.
pub async fn last_sends(
    db: &sqlx::SqlitePool,
) -> Result<BTreeMap<String, (i64, String)>, sqlx::Error> {
    let rows: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT s.printer, s.id, s.sent_as FROM sends s \
         WHERE s.id = (SELECT MAX(id) FROM sends WHERE printer = s.printer)",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(p, id, n)| (p, (id, n))).collect())
}

/// Whether `state` is on the print sent as `sent_as`.
fn on(state: &PrinterState, sent_as: &str) -> bool {
    state.job.as_ref().is_some_and(|j| j.name == sent_as)
        && !matches!(state.status, PrinterStatus::Idle | PrinterStatus::Offline)
}

/// `GET /api/printers/{bam_id}/drawing`: the drawing of the print the
/// printer is on, as stored (pop_gcode::drawing), when POP sent it and it
/// has one.
pub async fn drawing(State(state): State<AppState>, UrlPath(bam_id): UrlPath<String>) -> Response {
    let none = || {
        (
            StatusCode::NOT_FOUND,
            "that printer is on no print POP has a drawing of",
        )
            .into_response()
    };
    let printer = state
        .tower
        .borrow()
        .iter()
        .find(|p| p.id == bam_id)
        .cloned();
    let Some(printer) = printer else {
        return none();
    };
    let sends = match last_sends(&state.db).await {
        Ok(s) => s,
        Err(e) => return (StatusCode::SERVICE_UNAVAILABLE, e.to_string()).into_response(),
    };
    let Some((send, sent_as)) = sends.get(&bam_id) else {
        return none();
    };
    if !on(&printer.state, sent_as) {
        return none();
    }
    let Some(dir) = state.files_dir.clone() else {
        return none();
    };
    match tokio::fs::read(of_send(&dir, *send)).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                // A send's drawing never changes; another print is another
                // send.
                (header::CACHE_CONTROL, "private, max-age=86400"),
            ],
            [(header::ETAG, format!("\"send-{send}\""))],
            bytes,
        )
            .into_response(),
        Err(_) => none(),
    }
}

/// What is kept of a printer between its reports.
#[derive(Debug)]
struct Watched {
    send: i64,
    drawing: Option<Arc<Drawing>>,
    /// Its place in the file, and since when it has been there.
    position: Option<(u64, Instant)>,
    /// Its layer by its own count, since when, and how long the one before
    /// took.
    layer: Option<(u32, Instant, Option<Duration>)>,
}

/// Where each printer is on its drawing, kept between reports.
#[derive(Debug, Default)]
pub struct Drawings {
    watched: HashMap<String, Watched>,
}

impl Drawings {
    /// Load the drawings of the prints last sent, as `sends` names them;
    /// one already loaded is kept.
    pub async fn sent(
        &mut self,
        files_dir: Option<&Path>,
        sends: &BTreeMap<String, (i64, String)>,
    ) {
        self.watched
            .retain(|p, w| sends.get(p).is_some_and(|(s, _)| *s == w.send));
        for (printer, (send, _)) in sends {
            if self.watched.contains_key(printer) {
                continue;
            }
            let drawing = match files_dir {
                Some(dir) => match tokio::fs::read(of_send(dir, *send)).await {
                    Ok(b) => match Drawing::decode(&b, Limits::default()) {
                        Ok(d) => Some(Arc::new(d)),
                        Err(e) => {
                            tracing::error!("send {send}'s drawing: {e}");
                            None
                        }
                    },
                    Err(_) => None,
                },
                None => None,
            };
            self.watched.insert(
                printer.clone(),
                Watched {
                    send: *send,
                    drawing,
                    position: None,
                    layer: None,
                },
            );
        }
    }

    /// Where `printer`, reporting `state`, is on the drawing of the print POP
    /// last sent it, `sent_as`, as of `now`: none when it is not on that
    /// print, or the print has no drawing.
    pub fn now(
        &mut self,
        printer: &str,
        sent_as: Option<&str>,
        state: &PrinterState,
        now: Instant,
    ) -> Option<DrawingNow> {
        let w = self.watched.get_mut(printer)?;
        if !sent_as.is_some_and(|n| on(state, n)) {
            w.position = None;
            w.layer = None;
            return None;
        }
        let d = w.drawing.clone()?;
        let layers = d.layers.len();
        // How long it has stood still, and how long its layer has taken.
        let still = state.position.map(|p| match w.position {
            Some((q, since)) if q == p => now.duration_since(since),
            _ => {
                w.position = Some((p, now));
                Duration::ZERO
            }
        });
        if let Some(l) = state.layer.map(|l| l.current) {
            match w.layer {
                Some((k, _, _)) if k == l => {}
                Some((k, since, _)) if l == k + 1 => {
                    w.layer = Some((l, now, Some(now.duration_since(since))))
                }
                _ => w.layer = Some((l, now, None)),
            }
        }
        let whole = |approximate| DrawingNow {
            layer: layers as u32 - 1,
            layers: layers as u32,
            fraction: 1.0,
            nozzle: None,
            approximate,
            stopped: false,
        };
        if state.status == PrinterStatus::Done {
            return Some(whole(false));
        }
        let place = if let Some(p) = state.position {
            let at = d.locate(p);
            DrawingNow {
                layer: at.layer as u32,
                layers: layers as u32,
                fraction: at.fraction as f32,
                nozzle: at.nozzle.map(|(x, y)| [x as f32, y as f32]),
                approximate: false,
                stopped: false,
            }
        } else if let Some((l, since, took)) = w.layer {
            // Bambu counts layers from 1; 0 is before the first.
            let layer = (l.max(1) as usize - 1).min(layers - 1);
            let fraction = match took {
                Some(t) if !t.is_zero() => {
                    (now.duration_since(since).as_secs_f32() / t.as_secs_f32()).min(0.95)
                }
                _ => 0.0,
            };
            DrawingNow {
                layer: layer as u32,
                layers: layers as u32,
                fraction,
                nozzle: None,
                approximate: true,
                stopped: false,
            }
        } else {
            // Saying nothing of how far, it is drawn nowhere.
            let p = state.progress?;
            let at = d.locate((f64::from(p) * d.file_bytes as f64) as u64);
            DrawingNow {
                layer: at.layer as u32,
                layers: layers as u32,
                fraction: at.fraction as f32,
                nozzle: None,
                approximate: true,
                stopped: false,
            }
        };
        Some(DrawingNow {
            stopped: state.status != PrinterStatus::Printing
                || still.is_some_and(|s| s >= STALE_AFTER),
            ..place
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pop_printers::{Job, Layer};

    /// Ten layers, each a 10 mm square.
    fn ten() -> Arc<Drawing> {
        let mut f = String::from("G90\nM83\n");
        for z in 1..=10 {
            f += ";LAYER_CHANGE\n";
            f += &format!("G1 X0 Y0 Z{}\n", f64::from(z) * 0.2);
            for (x, y) in [(10, 0), (10, 10), (0, 10), (0, 0)] {
                f += &format!("G1 X{x} Y{y} E0.5\n");
            }
        }
        Arc::new(Drawing::read(f.as_bytes(), Limits::default()).unwrap())
    }

    fn watching(d: Arc<Drawing>) -> Drawings {
        let mut w = Drawings::default();
        w.watched.insert(
            "p".into(),
            Watched {
                send: 1,
                drawing: Some(d),
                position: None,
                layer: None,
            },
        );
        w
    }

    fn printing(f: impl FnOnce(&mut PrinterState)) -> PrinterState {
        let mut s = PrinterState {
            status: PrinterStatus::Printing,
            job: Some(Job {
                name: "a.gcode".into(),
                owner: None,
            }),
            ..PrinterState::idle()
        };
        f(&mut s);
        s
    }

    #[test]
    fn its_place_in_the_file_names_its_layer_exactly() {
        let d = ten();
        let mut w = watching(d.clone());
        let at = d.layers[6].offset + 1;
        let now = w
            .now(
                "p",
                Some("a.gcode"),
                &printing(|s| s.position = Some(at)),
                Instant::now(),
            )
            .unwrap();
        assert_eq!((now.layer, now.layers, now.approximate), (6, 10, false));
        // Not the print POP sent: nothing to draw.
        assert_eq!(
            w.now(
                "p",
                Some("b.gcode"),
                &printing(|s| s.position = Some(at)),
                Instant::now()
            ),
            None
        );
    }

    #[test]
    fn a_layer_count_alone_is_reckoned_along_by_how_long_the_last_layer_took() {
        let mut w = watching(ten());
        let t0 = Instant::now();
        let on = |n| {
            printing(move |s| {
                s.layer = Some(Layer {
                    current: n,
                    total: Some(10),
                })
            })
        };
        // Its first layer: how long one takes isn't known yet.
        let first = w.now("p", Some("a.gcode"), &on(1), t0).unwrap();
        assert_eq!(
            (first.layer, first.fraction, first.approximate),
            (0, 0.0, true)
        );
        // The second began 60 s in; 30 s later it is half done.
        w.now("p", Some("a.gcode"), &on(2), t0 + Duration::from_secs(60));
        let half = w
            .now("p", Some("a.gcode"), &on(2), t0 + Duration::from_secs(90))
            .unwrap();
        assert_eq!(half.layer, 1);
        assert!((half.fraction - 0.5).abs() < 1e-6, "{half:?}");
        // Taking longer than the last, it is never drawn done.
        let long = w
            .now("p", Some("a.gcode"), &on(2), t0 + Duration::from_secs(1000))
            .unwrap();
        assert_eq!(long.fraction, 0.95);
        // A layer past the drawing's last is its last.
        let past = w
            .now(
                "p",
                Some("a.gcode"),
                &on(40),
                t0 + Duration::from_secs(1001),
            )
            .unwrap();
        assert_eq!(past.layer, 9);
    }

    #[test]
    fn progress_alone_is_taken_as_as_far_into_the_file() {
        let d = ten();
        let mut w = watching(d.clone());
        let now = w
            .now(
                "p",
                Some("a.gcode"),
                &printing(|s| s.progress = Some(0.55)),
                Instant::now(),
            )
            .unwrap();
        let at = d.locate((0.55 * d.file_bytes as f64) as u64);
        assert_eq!(
            (now.layer, now.approximate, now.nozzle),
            (at.layer as u32, true, None)
        );
    }

    #[test]
    fn a_printer_printing_but_standing_still_in_its_file_is_shown_stopped() {
        let d = ten();
        let mut w = watching(d.clone());
        let t0 = Instant::now();
        let at = |p| printing(move |s| s.position = Some(p));
        let p = d.layers[2].offset + 5;
        assert!(!w.now("p", Some("a.gcode"), &at(p), t0).unwrap().stopped);
        let just = t0 + STALE_AFTER - Duration::from_millis(1);
        assert!(!w.now("p", Some("a.gcode"), &at(p), just).unwrap().stopped);
        assert!(
            w.now("p", Some("a.gcode"), &at(p), t0 + STALE_AFTER)
                .unwrap()
                .stopped
        );
        // Moving again, it carries on.
        let later = t0 + STALE_AFTER + Duration::from_secs(1);
        assert!(
            !w.now("p", Some("a.gcode"), &at(p + 1), later)
                .unwrap()
                .stopped
        );
    }
}
