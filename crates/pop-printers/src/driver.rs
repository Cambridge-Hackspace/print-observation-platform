//! The interface every printer driver implements (#25).

use std::{fmt, future::Future, path::PathBuf, pin::Pin};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use ts_rs::TS;

use crate::state::PrinterState;

/// What a driver can do. POP offers only what a printer's driver supports:
/// no start button for a printer it can only watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
pub struct Capabilities {
    pub status: bool,
    pub upload: bool,
    pub start: bool,
    pub camera: bool,
    pub errors: bool,
}

/// Why a driver stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError(pub String);

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DriverError {}

/// Where a driver reports its printer's state. Cheap to clone.
#[derive(Clone)]
pub struct Reporter {
    tx: mpsc::UnboundedSender<PrinterState>,
}

impl Reporter {
    pub(crate) fn new(tx: mpsc::UnboundedSender<PrinterState>) -> Self {
        Self { tx }
    }

    /// Report the printer's state as it is now.
    pub fn report(&self, state: PrinterState) {
        // The fleet outlives its drivers; if it has gone, so has everyone
        // who would read this.
        let _ = self.tx.send(state);
    }
}

pub type DriverFuture = Pin<Box<dyn Future<Output = Result<(), DriverError>> + Send>>;

/// A printer driver: a task that stays connected to one printer, reporting
/// its state, until it fails.
///
/// A driver need not reconnect on its own: when `run` returns, with an error
/// or not, or panics, its supervisor reports the printer offline and starts
/// a fresh driver, waiting longer between tries while it keeps failing. A
/// driver that can reconnect more cleverly (resuming a session, say) may do
/// so inside `run`.
///
/// Making a driver must not connect to anything: the fleet makes one to ask
/// its capabilities, and a fresh one each time it starts it.
pub trait Driver: Send + 'static {
    fn capabilities(&self) -> Capabilities;
    fn run(self: Box<Self>, reporter: Reporter) -> DriverFuture;
    /// What sends a print to this printer and starts it (#28), when the
    /// driver can: apart from `run`, which only watches, so a print is sent
    /// while the printer is watched and whether or not it is. Making one,
    /// like making a driver, connects to nothing.
    fn sender(&self) -> Option<Box<dyn Sender>> {
        None
    }
}

/// A print to send: its file on POP's disk, and the name to give it on the
/// printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintFile {
    pub path: PathBuf,
    pub name: String,
    /// Which plate of a `.gcode.3mf` sent whole to print (#32); 1 for any
    /// other file.
    pub plate: u32,
}

/// Why a print was not started, in words for the member at the kiosk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// The printer said no: busy, out of room, or as it said.
    Refused(String),
    /// POP could not reach it, or it did not answer as it should.
    Unreachable(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(why) | Self::Unreachable(why) => f.write_str(why),
        }
    }
}

/// Sent and started: the name the printer gave the file, which is the name
/// its job is then reported by (a printer may tidy a name it is given).
pub type SendFuture = Pin<Box<dyn Future<Output = Result<String, SendError>> + Send>>;

/// `file` as a multipart part, streamed from POP's disk, for a printer's
/// upload. POP's own file is opened first: a print it cannot read asks the
/// printer nothing.
pub(crate) async fn file_part(file: &PrintFile) -> Result<reqwest::multipart::Part, SendError> {
    let f = tokio::fs::File::open(&file.path)
        .await
        .map_err(|e| SendError::Unreachable(format!("POP could not read the print: {e}")))?;
    let len = f.metadata().await.map(|m| m.len()).ok();
    let body = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(f));
    let part = match len {
        Some(n) => reqwest::multipart::Part::stream_with_length(body, n),
        None => reqwest::multipart::Part::stream(body),
    };
    Ok(part
        .file_name(file.name.clone())
        .mime_str("application/octet-stream")
        .expect("a valid media type"))
}

/// Sends a print to one printer and starts it (#28). The file is sent only
/// now, never staged early. On any error nothing is left half-done: what
/// was uploaded is taken off the printer again, as far as it will let POP.
pub trait Sender: Send + Sync {
    fn send(&self, file: PrintFile) -> SendFuture;
    /// Whether the printer takes a `.gcode.3mf` whole, as a Bambu printer
    /// does; otherwise it is sent the plate's G-code.
    fn takes_3mf(&self) -> bool {
        false
    }
    /// Whether the printer prints binary G-code (`.bgcode`, #206), as a
    /// Prusa printer does; Klipper and OctoPrint print text G-code only.
    fn takes_bgcode(&self) -> bool {
        false
    }
}
