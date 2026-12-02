//! A printer on the kiosk box's USB port (#34): POP is its print host, and
//! streams the G-code itself, as Marlin's own hosts do.
//!
//! Each line goes as `N<n> <command>*<checksum>`, one at a time, the next
//! only once the printer says `ok`. A line the printer asks for again
//! (`Resend: <n>`) is sent again from where it asks. An `ok` that never
//! comes is not taken as lost: the line is sent again under the same number,
//! which the printer runs if it never had it and refuses as a repeat if it
//! did, asking for the next. So no line is skipped or run twice, whatever
//! the wire does to them.
//!
//! A firmware error stops the stream where it is, and the printer needs a
//! hand: halted (`kill()`, a thermal error), the print has stopped; a
//! printer that asks the host to pause (`//action:pause`, as on filament
//! running out) keeps its place. POP does not resume a print yet.

use std::{
    collections::HashMap,
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
};

use crate::{
    driver::{
        Capabilities, Driver, DriverError, DriverFuture, PrintFile, Reporter, SendError,
        SendFuture, Sender,
    },
    errors::PrinterError,
    state::{Job, PrinterState, PrinterStatus},
};

/// What a USB printer is reached through: its serial port, or in a test, a
/// fake's end of a pipe.
pub trait Link: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Link for T {}

type Opening = Pin<Box<dyn Future<Output = io::Result<Box<dyn Link>>> + Send>>;

/// Opens the link, afresh each time the driver starts.
pub type Opener = Arc<dyn Fn() -> Opening + Send + Sync>;

/// The serial port `device` at `baud`.
pub fn serial(device: String, baud: u32) -> Opener {
    Arc::new(move || {
        let (device, baud) = (device.clone(), baud);
        Box::pin(async move {
            let port = tokio_serial::SerialStream::open(&tokio_serial::new(&device, baud))
                .map_err(io::Error::other)?;
            Ok(Box::new(port) as Box<dyn Link>)
        })
    })
}

/// A device and its speed from BAM!'s address: `/dev/ttyACM0`, or
/// `/dev/ttyUSB0@250000`; 115200 baud unless it says.
pub fn device_and_baud(address: &str) -> Result<(String, u32), String> {
    match address.rsplit_once('@') {
        None => Ok((address.to_owned(), 115_200)),
        Some((d, b)) => match b.parse::<u32>() {
            Ok(n) if n > 0 => Ok((d.to_owned(), n)),
            _ => Err(format!(
                "{address:?}: a USB printer's address is its device, with its baud after an @ if it isn't 115200, as /dev/ttyUSB0@250000"
            )),
        },
    }
}

/// A print handed to the running host.
struct Print {
    name: String,
    lines: Vec<String>,
    /// Where each line ends in the file.
    ends: Vec<u64>,
    answer: oneshot::Sender<Result<(), SendError>>,
}

/// The hosts running now, by device, for a sender to hand its print to.
static HOSTS: LazyLock<Mutex<HashMap<String, mpsc::Sender<Print>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A Marlin printer on a USB port.
#[derive(Clone)]
pub struct UsbSerial {
    /// Names it among the hosts: the device, as BAM! has it.
    pub device: String,
    pub open: Opener,
    /// How long the printer may take to answer when it is connected.
    pub answer_within: Duration,
    /// How long without a word from the printer before the line in flight
    /// is sent again. Marlin says `busy` every few seconds through a long
    /// move or a heat-up, and any word counts.
    pub stall_after: Duration,
    /// How many times in a row a line is sent again with no word back
    /// before the printer is taken as gone.
    pub stalls: u32,
}

impl UsbSerial {
    pub fn new(device: impl Into<String>, open: Opener) -> Self {
        Self {
            device: device.into(),
            open,
            answer_within: Duration::from_secs(5),
            stall_after: Duration::from_secs(60),
            stalls: 5,
        }
    }
}

/// `line` as a numbered line with its checksum: `N<n> <line>*<sum>`.
pub fn numbered(n: u64, line: &str) -> String {
    let body = format!("N{n} {line}");
    let sum = body.bytes().fold(0u8, |a, b| a ^ b);
    format!("{body}*{sum}")
}

/// The commands of a G-code file, as they are sent: comments and blank
/// lines left out.
pub fn commands(gcode: &str) -> Vec<String> {
    commands_at(gcode.as_bytes())
        .into_iter()
        .map(|(c, _)| c)
        .collect()
}

/// [`commands`], each with where its line ends in the file, in bytes: so
/// with a command done, the printer has had the file that far (#95).
pub fn commands_at(gcode: &[u8]) -> Vec<(String, u64)> {
    let mut at = 0u64;
    let mut out = Vec::new();
    for line in gcode.split_inclusive(|&b| b == b'\n') {
        at += line.len() as u64;
        let text = String::from_utf8_lossy(line);
        let c = text.split(';').next().unwrap_or_default().trim();
        if !c.is_empty() {
            out.push((c.to_owned(), at));
        }
    }
    out
}

/// What the firmware said it is (`M115`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Firmware {
    pub name: Option<String>,
    /// Its capabilities, as `Cap:<NAME>:<0|1>` lines say.
    pub caps: HashMap<String, bool>,
}

impl Firmware {
    /// Read one line of an `M115` answer into what is known.
    pub fn read(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix("Cap:")
            && let Some((name, on)) = rest.rsplit_once(':')
        {
            self.caps.insert(name.to_owned(), on.trim() == "1");
        } else if let Some(rest) = line.split_once("FIRMWARE_NAME:").map(|x| x.1) {
            // "FIRMWARE_NAME:Marlin 2.1.2.4 (Jun 1 2024) SOURCE_CODE_URL:..."
            let name = rest.split(" SOURCE_CODE_URL").next().unwrap_or(rest).trim();
            self.name = Some(name.to_owned());
        }
    }
}

/// What a line from the printer means to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    Ok,
    /// Send again from line `n`.
    Resend(u64),
    /// It's busy, or reporting: alive, nothing to act on.
    Alive,
    /// It asks the host to pause, keeping its place.
    Pause(String),
    /// It has stopped for an error.
    Halted(String),
}

/// Read one line from the printer.
pub fn hear(line: &str) -> Heard {
    let l = line.trim();
    if l == "ok" || l.starts_with("ok ") {
        return Heard::Ok;
    }
    for p in ["Resend:", "rs "] {
        if let Some(n) = l.strip_prefix(p).and_then(|n| n.trim().parse().ok()) {
            return Heard::Resend(n);
        }
    }
    if let Some(a) = l.strip_prefix("//action:") {
        if a.starts_with("pause") {
            return Heard::Pause(
                "the printer paused the print, as it does when its filament runs out".into(),
            );
        }
        return Heard::Alive;
    }
    if let Some(e) = l.strip_prefix("Error:") {
        // These a resend follows: the wire's fault, not the printer's.
        let wire = [
            "checksum",
            "Line Number",
            "No Checksum",
            "No Line Number",
            "Format error",
        ];
        if wire.iter().any(|w| e.contains(w)) {
            return Heard::Alive;
        }
        return Heard::Halted(e.trim().to_owned());
    }
    Heard::Alive
}

fn fail(m: impl Into<String>) -> DriverError {
    DriverError(m.into())
}

/// The host's end of the link, line by line.
struct Wire {
    read: BufReader<tokio::io::ReadHalf<Box<dyn Link>>>,
    write: tokio::io::WriteHalf<Box<dyn Link>>,
}

impl Wire {
    async fn send(&mut self, line: &str) -> Result<(), DriverError> {
        self.write
            .write_all(format!("{line}\n").as_bytes())
            .await
            .map_err(|e| fail(format!("writing to the printer: {e}")))?;
        self.write
            .flush()
            .await
            .map_err(|e| fail(format!("writing to the printer: {e}")))
    }

    /// The next line, or none within `within`.
    async fn line(&mut self, within: Duration) -> Result<Option<String>, DriverError> {
        let mut l = String::new();
        match tokio::time::timeout(within, self.read.read_line(&mut l)).await {
            Err(_) => Ok(None),
            Ok(Ok(0)) => Err(fail("the printer's USB connection closed")),
            Ok(Ok(_)) => Ok(Some(l)),
            Ok(Err(e)) => Err(fail(format!("reading from the printer: {e}"))),
        }
    }

    /// Send `line` and wait for its `ok`, reading what came on the way.
    async fn ask(
        &mut self,
        line: &str,
        within: Duration,
        mut each: impl FnMut(&str),
    ) -> Result<(), DriverError> {
        self.send(line).await?;
        loop {
            match self.line(within).await? {
                None => return Err(fail("the printer didn't answer")),
                Some(l) => {
                    if hear(&l) == Heard::Ok {
                        return Ok(());
                    }
                    each(l.trim());
                }
            }
        }
    }
}

/// How a stream ended.
enum Ended {
    Done,
    Stopped(PrinterState),
}

impl UsbSerial {
    /// `job`'s state, with `sent` of its `total` bytes of commands done, and
    /// the file read to `position`.
    fn state(
        &self,
        status: PrinterStatus,
        job: &str,
        (sent, total): (usize, usize),
        position: u64,
    ) -> PrinterState {
        PrinterState {
            status,
            position: Some(position),
            progress: Some(if total == 0 {
                1.0
            } else {
                sent as f32 / total as f32
            }),
            job: Some(Job {
                name: job.to_owned(),
                owner: None,
            }),
            ..PrinterState::idle()
        }
    }

    /// Stream `lines`, as the module says.
    async fn stream(
        &self,
        wire: &mut Wire,
        r: &Reporter,
        name: &str,
        lines: &[String],
        ends: &[u64],
    ) -> Result<Ended, DriverError> {
        // Numbered from 1, the printer told the count starts again.
        wire.ask(&numbered(0, "M110 N0"), self.answer_within, |_| {})
            .await?;
        let total: usize = lines.iter().map(String::len).sum();
        // How far into the file the printer has had, with i lines done.
        let read = |i: usize| if i == 0 { 0 } else { ends[i - 1] };
        let mut done_bytes = 0usize;
        let mut i = 0usize; // the line in flight, from 0
        let mut resend: Option<u64> = None;
        let mut quiet = 0u32;
        r.report(self.state(PrinterStatus::Printing, name, (0, total), 0));
        if !lines.is_empty() {
            wire.send(&numbered(1, &lines[0])).await?;
        }
        while i < lines.len() {
            let Some(l) = wire.line(self.stall_after).await? else {
                quiet += 1;
                if quiet >= self.stalls {
                    return Err(fail(
                        "the printer stopped answering partway through the print",
                    ));
                }
                // Its ok never came: the same line again, under its number.
                let n = i as u64 + 1;
                tracing::warn!(
                    "usb {}: no answer to line {n}: sending it again",
                    self.device
                );
                wire.send(&numbered(n, &lines[i])).await?;
                continue;
            };
            quiet = 0;
            match hear(&l) {
                Heard::Ok => {
                    match resend.take() {
                        Some(k) if k >= 1 && (k as usize) <= lines.len() => {
                            i = (k - 1) as usize;
                        }
                        Some(k) => {
                            return Ok(Ended::Stopped(PrinterState {
                                status: PrinterStatus::NeedsHand,
                                error: Some(PrinterError::raw(format!(
                                    "the printer asked for line {k}, which the print hasn't"
                                ))),
                                ..self.state(
                                    PrinterStatus::NeedsHand,
                                    name,
                                    (done_bytes, total),
                                    read(i),
                                )
                            }));
                        }
                        None => {
                            done_bytes += lines[i].len();
                            i += 1;
                            r.report(self.state(
                                PrinterStatus::Printing,
                                name,
                                (done_bytes, total),
                                read(i),
                            ));
                        }
                    }
                    if i < lines.len() {
                        wire.send(&numbered(i as u64 + 1, &lines[i])).await?;
                    }
                }
                Heard::Resend(k) => resend = Some(k),
                Heard::Alive => {}
                Heard::Pause(why) => {
                    return Ok(Ended::Stopped(PrinterState {
                        error: Some(PrinterError::raw(why)),
                        held: true,
                        ..self.state(PrinterStatus::NeedsHand, name, (done_bytes, total), read(i))
                    }));
                }
                Heard::Halted(why) => {
                    return Ok(Ended::Stopped(PrinterState {
                        error: Some(PrinterError::raw(why)),
                        held: false,
                        ..self.state(PrinterStatus::NeedsHand, name, (done_bytes, total), read(i))
                    }));
                }
            }
        }
        Ok(Ended::Done)
    }
}

impl Driver for UsbSerial {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            status: true,
            upload: true,
            start: true,
            errors: true,
            ..Capabilities::default()
        }
    }

    fn sender(&self) -> Option<Box<dyn Sender>> {
        Some(Box::new(UsbSender {
            device: self.device.clone(),
        }))
    }

    fn run(self: Box<Self>, r: Reporter) -> DriverFuture {
        Box::pin(async move {
            let link = (self.open)()
                .await
                .map_err(|e| fail(format!("POP couldn't open {}: {e}", self.device)))?;
            let (read, write) = tokio::io::split(link);
            let mut wire = Wire {
                read: BufReader::new(read),
                write,
            };
            // A printer resets when its port opens, and greets: wait for it,
            // then ask what it is.
            let mut firmware = Firmware::default();
            while let Some(l) = wire.line(Duration::from_millis(1500)).await? {
                if l.trim() == "start" {
                    break;
                }
            }
            wire.ask(&numbered(0, "M110 N0"), self.answer_within, |_| {})
                .await?;
            wire.ask(&numbered(1, "M115"), self.answer_within, |l| {
                firmware.read(l)
            })
            .await?;
            tracing::info!(
                "usb {}: {} ({} capabilities)",
                self.device,
                firmware
                    .name
                    .as_deref()
                    .unwrap_or("firmware that didn't say its name"),
                firmware.caps.len()
            );
            let (tx, mut jobs) = mpsc::channel::<Print>(1);
            HOSTS.lock().unwrap().insert(self.device.clone(), tx);
            let gone = scopeguard(self.device.clone());
            let mut now = PrinterState::idle();
            r.report(now.clone());
            loop {
                tokio::select! {
                    job = jobs.recv() => {
                        let Some(job) = job else { break };
                        let busy = match now.status {
                            PrinterStatus::NeedsHand => Some("The printer needs a hand first."),
                            PrinterStatus::Printing => Some("The printer is printing."),
                            _ => None,
                        };
                        if let Some(why) = busy {
                            let _ = job.answer.send(Err(SendError::Refused(why.into())));
                            continue;
                        }
                        let _ = job.answer.send(Ok(()));
                        now = match self.stream(&mut wire, &r, &job.name, &job.lines, &job.ends).await? {
                            Ended::Done => {
                                let total: usize = job.lines.iter().map(String::len).sum();
                                let end = job.ends.last().copied().unwrap_or(0);
                                self.state(PrinterStatus::Done, &job.name, (total, total), end)
                            }
                            Ended::Stopped(s) => s,
                        };
                        r.report(now.clone());
                    }
                    l = wire.line(Duration::from_secs(3600)) => {
                        // Idle: an error is still the printer's. The first
                        // stands: Marlin follows its cause with "Printer
                        // halted", which says less.
                        if let Some(l) = l?
                            && let Heard::Halted(why) = hear(&l)
                            && now.status != PrinterStatus::NeedsHand
                        {
                            now = PrinterState {
                                status: PrinterStatus::NeedsHand,
                                error: Some(PrinterError::raw(why)),
                                ..PrinterState::idle()
                            };
                            r.report(now.clone());
                        }
                    }
                }
            }
            drop(gone);
            Ok(())
        })
    }
}

/// Takes `device` off the hosts when dropped, however the driver ends.
fn scopeguard(device: String) -> impl Drop {
    struct Gone(String);
    impl Drop for Gone {
        fn drop(&mut self) {
            HOSTS.lock().unwrap().remove(&self.0);
        }
    }
    Gone(device)
}

/// Hands a print to the host running for its device.
pub struct UsbSender {
    device: String,
}

impl Sender for UsbSender {
    fn send(&self, file: PrintFile) -> SendFuture {
        let device = self.device.clone();
        Box::pin(async move {
            let text = tokio::fs::read(&file.path)
                .await
                .map_err(|e| SendError::Unreachable(format!("POP couldn't read the print: {e}")))?;
            let (lines, ends) = commands_at(&text).into_iter().unzip();
            let host = HOSTS.lock().unwrap().get(&device).cloned();
            let Some(host) = host else {
                return Err(SendError::Unreachable(format!(
                    "POP isn't connected to the printer on {device}"
                )));
            };
            let (answer, said) = oneshot::channel();
            host.send(Print {
                name: file.name.clone(),
                lines,
                ends,
                answer,
            })
            .await
            .map_err(|_| SendError::Unreachable("the printer's connection closed".into()))?;
            match said.await {
                Ok(Ok(())) => Ok(file.name),
                Ok(Err(e)) => Err(e),
                Err(_) => Err(SendError::Unreachable(
                    "the printer's connection closed".into(),
                )),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_numbered_and_summed_as_marlin_checks_it() {
        // Marlin's checksum: every byte before the '*', XORed.
        assert_eq!(numbered(1, "G28"), "N1 G28*18");
        assert_eq!(numbered(0, "M110 N0"), "N0 M110 N0*125");
        let line = numbered(42, "G1 X10 Y20 E0.5");
        let (body, sum) = line.rsplit_once('*').unwrap();
        assert_eq!(body.bytes().fold(0u8, |a, b| a ^ b).to_string(), sum);
    }

    #[test]
    fn comments_and_blank_lines_are_left_out() {
        assert_eq!(
            commands("; sliced\nG28 ; home\n\n  G1 X1  \n;only a comment\nM84"),
            ["G28", "G1 X1", "M84"]
        );
    }

    #[test]
    fn what_the_printer_says_is_read() {
        assert_eq!(hear("ok"), Heard::Ok);
        assert_eq!(hear("ok T:200.0 /200.0"), Heard::Ok);
        assert_eq!(hear("Resend: 7"), Heard::Resend(7));
        assert_eq!(hear("rs 7"), Heard::Resend(7));
        assert_eq!(hear("echo:busy: processing"), Heard::Alive);
        assert_eq!(hear("Error:checksum mismatch, Last Line: 6"), Heard::Alive);
        assert_eq!(
            hear("Error:Line Number is not Last Line Number+1, Last Line: 6"),
            Heard::Alive
        );
        assert_eq!(
            hear("Error:Thermal Runaway, system stopped! Heater_ID: 0"),
            Heard::Halted("Thermal Runaway, system stopped! Heater_ID: 0".into())
        );
        assert!(matches!(hear("//action:pause"), Heard::Pause(_)));
        assert_eq!(hear("//action:notification Printing"), Heard::Alive);
        assert_eq!(hear("okay"), Heard::Alive, "not an ok");
    }

    #[test]
    fn the_firmware_says_what_it_is() {
        let mut f = Firmware::default();
        f.read("FIRMWARE_NAME:Marlin 2.1.2.4 (Jun  1 2024 12:00:00) SOURCE_CODE_URL:github.com/MarlinFirmware/Marlin PROTOCOL_VERSION:1.0");
        f.read("Cap:EMERGENCY_PARSER:1");
        f.read("Cap:AUTOREPORT_TEMP:0");
        assert_eq!(
            f.name.as_deref(),
            Some("Marlin 2.1.2.4 (Jun  1 2024 12:00:00)")
        );
        assert!(f.caps["EMERGENCY_PARSER"]);
        assert!(!f.caps["AUTOREPORT_TEMP"]);
    }

    #[test]
    fn an_address_may_say_its_baud() {
        assert_eq!(
            device_and_baud("/dev/ttyACM0"),
            Ok(("/dev/ttyACM0".into(), 115_200))
        );
        assert_eq!(
            device_and_baud("/dev/ttyUSB0@250000"),
            Ok(("/dev/ttyUSB0".into(), 250_000))
        );
        assert!(device_and_baud("/dev/ttyUSB0@fast").is_err());
        assert!(device_and_baud("/dev/ttyUSB0@0").is_err());
    }
}
