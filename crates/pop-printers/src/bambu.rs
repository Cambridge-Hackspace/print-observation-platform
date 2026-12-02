//! Bambu printers in LAN mode (#31): status over MQTT with TLS.
//!
//! The driver signs in to the printer's own MQTT broker on port 8883 as
//! `bblp`, with the printer's LAN access code, subscribes to
//! `device/<serial>/report`, and asks for the whole state (`pushall`). Some
//! models then send only what changed, so each report is merged into what
//! came before.
//!
//! The printer's certificate is self-signed. POP trusts it on first contact
//! and pins its SHA-256 fingerprint per printer ([`PinStore`]); a different
//! certificate later is refused, and the printer shows why rather than
//! reading as merely offline. So does an access code the printer refuses.
//!
//! Bambu does not document this protocol. The driver follows the community's
//! documentation of it (OpenBambuAPI), and [`TESTED_FIRMWARE`] records the
//! firmware it has been tested against.

use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex},
    time::Duration,
};

use rumqttc::{
    AsyncClient, ConnectionError, Event, MqttOptions, Packet, QoS, TlsConfiguration, Transport,
};
use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{
    driver::{Capabilities, Driver, DriverError, DriverFuture, Reporter},
    errors::PrinterError,
    state::{Job, Layer, PrinterState, PrinterStatus},
};

/// Firmware versions this driver has been run against on a real printer.
/// None yet: it is tested against POP's fake (`fakes::bambu`), which follows
/// OpenBambuAPI's documentation of the protocol as of 2026-11. Add a version
/// here, with the model, once a printer running it has been watched printing.
pub const TESTED_FIRMWARE: &[(&str, &str)] = &[];

/// Where printers' certificate fingerprints are kept, by serial number.
pub trait PinStore: Send + Sync {
    fn pinned(&self, serial: &str) -> Option<String>;
    fn pin(&self, serial: &str, fingerprint: &str);
}

/// Pins kept in memory, for tests. The server keeps its pins in its database
/// (`pop_server::pins`).
#[derive(Default)]
pub struct MemoryPins(Mutex<HashMap<String, String>>);

impl PinStore for MemoryPins {
    fn pinned(&self, serial: &str) -> Option<String> {
        self.0.lock().unwrap().get(serial).cloned()
    }
    fn pin(&self, serial: &str, fingerprint: &str) {
        self.0
            .lock()
            .unwrap()
            .insert(serial.to_owned(), fingerprint.to_owned());
    }
}

/// One Bambu printer.
#[derive(Clone)]
pub struct Bambu {
    pub host: String,
    pub port: u16,
    /// Its file server, FTP over implicit TLS (#32).
    pub ftps_port: u16,
    pub serial: String,
    pub access_code: String,
    pub pins: Arc<dyn PinStore>,
    /// How long the printer may take to accept the connection.
    pub answer_within: Duration,
    /// How long to keep showing a refusal (a changed certificate, a wrong
    /// access code) before trying again: an admin has to act, so trying
    /// sooner only fills the log.
    pub hold_after_refusal: Duration,
}

impl Bambu {
    pub fn new(
        host: impl Into<String>,
        serial: impl Into<String>,
        access_code: impl Into<String>,
        pins: Arc<dyn PinStore>,
    ) -> Self {
        Self {
            host: host.into(),
            port: 8883,
            ftps_port: 990,
            serial: serial.into(),
            access_code: access_code.into(),
            pins,
            answer_within: Duration::from_secs(15),
            hold_after_refusal: Duration::from_secs(300),
        }
    }
}

/// A certificate that does not match the pin, as the verifier found it.
#[derive(Debug, Clone)]
pub(crate) struct Mismatch {
    pub(crate) seen: String,
}

/// Where a pinned connection tells of a certificate that was not the pin.
pub(crate) type Mismatches = Arc<Mutex<Option<Mismatch>>>;

/// TLS that trusts `key`'s certificate on first contact and only it after,
/// with where a mismatch is told.
pub(crate) fn pinned_tls(
    key: &str,
    pins: Arc<dyn PinStore>,
) -> Result<(rustls::ClientConfig, Mismatches), rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mismatch = Arc::new(Mutex::new(None));
    let verifier = Pinning {
        serial: key.to_owned(),
        pins,
        provider: provider.clone(),
        mismatch: mismatch.clone(),
    };
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok((tls, mismatch))
}

/// Trusts a printer's certificate on first contact, then only that one.
struct Pinning {
    serial: String,
    pins: Arc<dyn PinStore>,
    provider: Arc<CryptoProvider>,
    mismatch: Arc<Mutex<Option<Mismatch>>>,
}

impl fmt::Debug for Pinning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pinning")
            .field("serial", &self.serial)
            .finish()
    }
}

pub fn fingerprint(der: &[u8]) -> String {
    hex::encode(Sha256::digest(der))
}

impl ServerCertVerifier for Pinning {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let seen = fingerprint(end_entity.as_ref());
        match self.pins.pinned(&self.serial) {
            None => {
                self.pins.pin(&self.serial, &seen);
                Ok(ServerCertVerified::assertion())
            }
            Some(pinned) if pinned == seen => Ok(ServerCertVerified::assertion()),
            Some(_) => {
                *self.mismatch.lock().unwrap() = Some(Mismatch { seen });
                Err(rustls::Error::General(
                    "the printer's certificate is not the one pinned".into(),
                ))
            }
        }
    }

    // The printer must still prove it holds the certificate's key.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// What the printer has reported so far, merged.
#[derive(Debug, Default, Clone)]
pub struct Report(pub Map<String, Value>);

impl Report {
    /// Merge one report's `print` fields over what came before.
    pub fn merge(&mut self, report: &Value) {
        if let Some(print) = report.get("print").and_then(Value::as_object) {
            for (k, v) in print {
                self.0.insert(k.clone(), v.clone());
            }
        }
    }

    fn u64(&self, k: &str) -> Option<u64> {
        self.0.get(k).and_then(Value::as_u64)
    }

    /// The printer's error, by Bambu's code, or None. Plain words come from
    /// the error catalog (#35).
    pub fn error(&self) -> Option<String> {
        let code = self.u64("print_error").filter(|c| *c != 0);
        let hms = self
            .0
            .get("hms")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|h| Some((h.get("attr")?.as_u64()?, h.get("code")?.as_u64()?)));
        match (code, hms) {
            (Some(c), _) => Some(format!("Bambu error {:04X}_{:04X}", c >> 16, c & 0xFFFF)),
            (None, Some((a, c))) => Some(format!(
                "Bambu HMS {:04X}_{:04X}_{:04X}_{:04X}",
                a >> 16,
                a & 0xFFFF,
                c >> 16,
                c & 0xFFFF
            )),
            _ => None,
        }
    }

    pub fn state(&self) -> PrinterState {
        let error = self.error();
        let status = match self.0.get("gcode_state").and_then(Value::as_str) {
            Some("PREPARE" | "SLICING" | "RUNNING") => PrinterStatus::Printing,
            // A pause with an error is the printer waiting for a person.
            Some("PAUSE") if self.u64("print_error").is_some_and(|c| c != 0) => {
                PrinterStatus::NeedsHand
            }
            Some("PAUSE") => PrinterStatus::Paused,
            Some("FINISH") => PrinterStatus::Done,
            Some("FAILED") => PrinterStatus::NeedsHand,
            // IDLE, or not said yet
            _ => PrinterStatus::Idle,
        };
        let has_print = status != PrinterStatus::Idle;
        // A pause for an error keeps the print on the printer, to resume
        // there; FAILED does not.
        let held = status == PrinterStatus::NeedsHand
            && self.0.get("gcode_state").and_then(Value::as_str) == Some("PAUSE");
        let progress = self
            .u64("mc_percent")
            .filter(|_| has_print)
            .map(|p| (p.min(100) as f32) / 100.0);
        let layer = self.u64("layer_num").filter(|_| has_print).map(|n| Layer {
            current: n as u32,
            total: self
                .u64("total_layer_num")
                .filter(|t| *t > 0)
                .map(|t| t as u32),
        });
        let seconds_left = self
            .u64("mc_remaining_time")
            .filter(|_| {
                matches!(
                    status,
                    PrinterStatus::Printing | PrinterStatus::Paused | PrinterStatus::NeedsHand
                )
            })
            .map(|m| m * 60);
        let job = self
            .0
            .get("subtask_name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty() && has_print)
            .map(|n| Job {
                name: n.to_owned(),
                owner: None,
            });
        PrinterState {
            status,
            progress,
            layer,
            seconds_left,
            job,
            error: error
                .filter(|_| status == PrinterStatus::NeedsHand)
                .map(PrinterError::raw),
            held,
            // It says its layer, and how far through the whole print it is.
            position: None,
        }
    }
}

fn fail(m: impl Into<String>) -> DriverError {
    DriverError(m.into())
}

impl Driver for Bambu {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            status: true,
            errors: true,
            ..Capabilities::default()
        }
    }

    fn sender(&self) -> Option<Box<dyn crate::driver::Sender>> {
        Some(Box::new(BambuSender {
            printer: self.clone(),
            started_within: Duration::from_secs(30),
        }))
    }

    fn run(self: Box<Self>, r: Reporter) -> DriverFuture {
        Box::pin(async move {
            let (tls, mismatch) =
                pinned_tls(&self.serial, self.pins.clone()).map_err(|e| fail(e.to_string()))?;
            let mut opts =
                MqttOptions::new(format!("pop-{}", self.serial), self.host.clone(), self.port);
            opts.set_credentials("bblp", self.access_code.clone());
            opts.set_keep_alive(Duration::from_secs(30));
            // A whole report from some models runs to tens of kilobytes.
            opts.set_max_packet_size(1 << 20, 1 << 16);
            opts.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(
                Arc::new(tls),
            )));
            let (client, mut events) = AsyncClient::new(opts, 16);
            let report_topic = format!("device/{}/report", self.serial);
            let request_topic = format!("device/{}/request", self.serial);

            // Shows a refusal an admin must act on, for a while, then lets
            // the fleet try again.
            let refused = |why: String| {
                let r = r.clone();
                let hold = self.hold_after_refusal;
                async move {
                    r.report(PrinterState {
                        error: Some(PrinterError::raw(why.clone())),
                        ..PrinterState::offline()
                    });
                    tokio::time::sleep(hold).await;
                    Err(fail(why))
                }
            };

            let mut report = Report::default();
            let mut connected = false;
            loop {
                let event = if connected {
                    events.poll().await
                } else {
                    match tokio::time::timeout(self.answer_within, events.poll()).await {
                        Ok(e) => e,
                        Err(_) => return Err(fail(format!("{} did not answer", self.host))),
                    }
                };
                match event {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        connected = true;
                        client
                            .subscribe(&report_topic, QoS::AtMostOnce)
                            .await
                            .map_err(|e| fail(e.to_string()))?;
                        let pushall =
                            json!({"pushing": {"sequence_id": "0", "command": "pushall"}});
                        client
                            .publish(&request_topic, QoS::AtMostOnce, false, pushall.to_string())
                            .await
                            .map_err(|e| fail(e.to_string()))?;
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) if p.topic == report_topic => {
                        match serde_json::from_slice::<Value>(&p.payload) {
                            Ok(v) => {
                                report.merge(&v);
                                if report.0.contains_key("gcode_state") {
                                    r.report(report.state());
                                }
                            }
                            Err(_) => tracing::warn!(
                                "bambu {}: an unreadable report, ignored",
                                self.serial
                            ),
                        }
                    }
                    Ok(_) => {}
                    Err(ConnectionError::ConnectionRefused(code)) => {
                        return refused(format!(
                            "the printer refused POP's sign-in ({code:?}): check its LAN access code"
                        ))
                        .await;
                    }
                    Err(e) => {
                        // Taken before awaiting: the lock must not be held across it.
                        let found = mismatch.lock().unwrap().take();
                        if let Some(m) = found {
                            return refused(format!(
                                "the printer's certificate changed (now {}): an admin must confirm it is the same printer",
                                &m.seen[..16]
                            ))
                            .await;
                        }
                        return Err(fail(format!(
                            "the connection to {} dropped: {e}",
                            self.host
                        )));
                    }
                }
            }
        })
    }
}

// ---- sending a print (#32) -------------------------------------------------

/// How to turn on what a Bambu printer needs before it takes a print from
/// POP, said whenever it doesn't.
pub const LAN_ONLY: &str = "A Bambu printer takes prints from POP only in LAN-only mode with Developer Mode on: on the printer's screen, turn on LAN-only mode, then Developer Mode under it.";

/// Sends a `.gcode.3mf` whole to a Bambu printer over FTPS, then starts the
/// chosen plate over MQTT (OpenBambuAPI's `project_file` command), and waits
/// for the printer to say it took the command.
pub struct BambuSender {
    printer: Bambu,
    /// How long the printer may take to answer the start command.
    pub started_within: Duration,
}

impl BambuSender {
    /// A sender for `printer`, waiting `started_within` for it to say it
    /// took the start command.
    pub fn new(printer: Bambu, started_within: Duration) -> Self {
        Self {
            printer,
            started_within,
        }
    }

    /// Whether the printer's certificate changed, as either connection found.
    fn changed(m: &Mismatches) -> Option<crate::driver::SendError> {
        m.lock().unwrap().take().map(|m| {
            crate::driver::SendError::Refused(format!(
                "the printer's certificate changed (now {}): an admin must confirm it is the same printer",
                &m.seen[..16]
            ))
        })
    }

    async fn upload(
        &self,
        file: &crate::driver::PrintFile,
    ) -> Result<(), crate::driver::SendError> {
        use crate::{
            driver::SendError,
            ftps::{FtpError, Ftps},
        };
        let p = &self.printer;
        let (tls, mismatch) = pinned_tls(&p.serial, p.pins.clone())
            .map_err(|e| SendError::Unreachable(e.to_string()))?;
        let mut ftp = match Ftps::sign_in(
            &p.host,
            p.ftps_port,
            tls,
            "bblp",
            &p.access_code,
            p.answer_within,
        )
        .await
        {
            Ok(f) => f,
            Err(e) => {
                return Err(Self::changed(&mismatch).unwrap_or(match e {
                    FtpError::Refused(530, _) => SendError::Refused(
                        "the printer refused POP's sign-in to its file server: check its LAN access code".into(),
                    ),
                    FtpError::Refused(c, w) => SendError::Refused(format!("the printer's file server said {c} {w}")),
                    FtpError::Unreachable(w) => SendError::Unreachable(format!("POP couldn't reach the printer: {w}")),
                }));
            }
        };
        let stored = ftp.store(&file.path, &file.name).await;
        if let Err(e) = stored {
            // Nothing half-sent is left on it, as far as it lets POP.
            let _ = ftp.delete(&file.name).await;
            ftp.quit().await;
            return Err(match e {
                FtpError::Refused(c, w) => {
                    SendError::Refused(format!("the printer wouldn't take the file: {c} {w}"))
                }
                FtpError::Unreachable(w) => {
                    SendError::Unreachable(format!("the file didn't reach the printer: {w}"))
                }
            });
        }
        ftp.quit().await;
        Ok(())
    }

    /// Take `name` off the printer again, as far as it lets POP.
    async fn take_back(&self, name: &str) {
        let p = &self.printer;
        let Ok((tls, _)) = pinned_tls(&p.serial, p.pins.clone()) else {
            return;
        };
        if let Ok(mut ftp) = crate::ftps::Ftps::sign_in(
            &p.host,
            p.ftps_port,
            tls,
            "bblp",
            &p.access_code,
            p.answer_within,
        )
        .await
        {
            if let Err(e) = ftp.delete(name).await {
                tracing::warn!("bambu {}: taking {name} back: {e}", p.serial);
            }
            ftp.quit().await;
        }
    }

    /// Ask the printer to print plate `plate` of `name`, and wait for it to
    /// say it took the command.
    async fn start(&self, name: &str, plate: u32) -> Result<(), crate::driver::SendError> {
        use crate::driver::SendError;
        let p = &self.printer;
        let (tls, mismatch) = pinned_tls(&p.serial, p.pins.clone())
            .map_err(|e| SendError::Unreachable(e.to_string()))?;
        let mut opts = MqttOptions::new(format!("pop-send-{}", p.serial), p.host.clone(), p.port);
        opts.set_credentials("bblp", p.access_code.clone());
        opts.set_keep_alive(Duration::from_secs(30));
        opts.set_max_packet_size(1 << 20, 1 << 16);
        opts.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(
            Arc::new(tls),
        )));
        let (client, mut events) = AsyncClient::new(opts, 16);
        let report_topic = format!("device/{}/report", p.serial);
        let request_topic = format!("device/{}/request", p.serial);
        let sequence = format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis())
        );
        let command = start_command(&sequence, name, plate);
        let deadline = tokio::time::Instant::now() + self.started_within;
        let answer = loop {
            let event = match tokio::time::timeout_at(deadline, events.poll()).await {
                Ok(e) => e,
                Err(_) => {
                    break Err(SendError::Unreachable(format!(
                        "the printer didn't say whether it started the print. {LAN_ONLY}"
                    )));
                }
            };
            match event {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    client
                        .subscribe(&report_topic, QoS::AtMostOnce)
                        .await
                        .map_err(|e| SendError::Unreachable(e.to_string()))?;
                }
                // Subscribed first, so its answer can't be missed.
                Ok(Event::Incoming(Packet::SubAck(_))) => {
                    client
                        .publish(&request_topic, QoS::AtMostOnce, false, command.to_string())
                        .await
                        .map_err(|e| SendError::Unreachable(e.to_string()))?;
                }
                Ok(Event::Incoming(Packet::Publish(m))) if m.topic == report_topic => {
                    let Ok(v) = serde_json::from_slice::<Value>(&m.payload) else {
                        continue;
                    };
                    if let Some(said) = answer_to(&v, &sequence) {
                        break said;
                    }
                }
                Ok(_) => {}
                Err(ConnectionError::ConnectionRefused(_)) => {
                    break Err(SendError::Refused(
                        "the printer refused POP's sign-in: check its LAN access code".into(),
                    ));
                }
                Err(e) => {
                    break Err(Self::changed(&mismatch).unwrap_or_else(|| {
                        SendError::Unreachable(format!(
                            "the connection to the printer dropped: {e}"
                        ))
                    }));
                }
            }
        };
        let _ = client.disconnect().await;
        answer
    }
}

/// The `project_file` command for plate `plate` of `name` on the printer's
/// storage, as OpenBambuAPI documents it. The print is named `name`, which
/// the printer then reports it by (`subtask_name`). It prints from the
/// external spool: which AMS slot holds which filament is not POP's to know.
pub fn start_command(sequence: &str, name: &str, plate: u32) -> Value {
    json!({"print": {
        "sequence_id": sequence,
        "command": "project_file",
        "param": format!("Metadata/plate_{plate}.gcode"),
        "url": format!("file:///sdcard/{name}"),
        "subtask_name": name,
        "project_id": "0", "profile_id": "0", "task_id": "0", "subtask_id": "0",
        "md5": "",
        "timelapse": false,
        "bed_type": "auto",
        "bed_levelling": true,
        "flow_cali": false,
        "vibration_cali": true,
        "layer_inspect": false,
        "use_ams": false,
        "ams_mapping": [],
    }})
}

/// What a report says of the command `sequence`, if it is its answer.
pub fn answer_to(report: &Value, sequence: &str) -> Option<Result<(), crate::driver::SendError>> {
    // A printer answers in the section the command was in, or, refusing an
    // unsigned command, in another.
    let answer = ["print", "system", "info"]
        .iter()
        .filter_map(|k| report.get(*k))
        .find(|s| s.get("sequence_id").and_then(Value::as_str) == Some(sequence))?;
    let result = answer
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if result.eq_ignore_ascii_case("success") {
        return Some(Ok(()));
    }
    let reason = answer
        .get("reason")
        .and_then(Value::as_str)
        .filter(|r| !r.is_empty())
        .unwrap_or(if result.is_empty() {
            "no reason given"
        } else {
            result
        });
    Some(Err(crate::driver::SendError::Refused(format!(
        "the printer refused to start it ({reason}). {LAN_ONLY}"
    ))))
}

impl crate::driver::Sender for BambuSender {
    fn send(&self, file: crate::driver::PrintFile) -> crate::driver::SendFuture {
        let me = Self {
            printer: self.printer.clone(),
            started_within: self.started_within,
        };
        Box::pin(async move {
            me.upload(&file).await?;
            match me.start(&file.name, file.plate).await {
                Ok(()) => Ok(file.name),
                Err(e) => {
                    me.take_back(&file.name).await;
                    Err(e)
                }
            }
        })
    }

    fn takes_3mf(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_answer_is_read_by_its_sequence() {
        use crate::driver::SendError;
        let ok =
            json!({"print": {"command": "project_file", "sequence_id": "7", "result": "SUCCESS"}});
        assert_eq!(answer_to(&ok, "7"), Some(Ok(())));
        assert_eq!(answer_to(&ok, "8"), None, "another command's");
        assert_eq!(
            answer_to(&json!({"print": {"gcode_state": "IDLE"}}), "7"),
            None
        );
        let no =
            json!({"print": {"sequence_id": "7", "result": "FAILED", "reason": "file not found"}});
        assert_eq!(
            answer_to(&no, "7"),
            Some(Err(SendError::Refused(format!(
                "the printer refused to start it (file not found). {LAN_ONLY}"
            ))))
        );
        let unsigned = json!({"system": {"sequence_id": "7", "result": "fail"}});
        assert_eq!(
            answer_to(&unsigned, "7"),
            Some(Err(SendError::Refused(format!(
                "the printer refused to start it (fail). {LAN_ONLY}"
            ))))
        );
    }

    #[test]
    fn the_start_command_names_the_plate_and_the_file() {
        let c = start_command("9", "benchy.gcode.3mf", 2);
        assert_eq!(c["print"]["param"], "Metadata/plate_2.gcode");
        assert_eq!(c["print"]["url"], "file:///sdcard/benchy.gcode.3mf");
        assert_eq!(c["print"]["subtask_name"], "benchy.gcode.3mf");
        assert_eq!(c["print"]["sequence_id"], "9");
        assert_eq!(c["print"]["command"], "project_file");
    }

    fn report(v: Value) -> Report {
        let mut r = Report::default();
        r.merge(&json!({ "print": v }));
        r
    }

    #[test]
    fn each_bambu_state_reads_as_pop_says() {
        for (bambu, pop) in [
            ("IDLE", PrinterStatus::Idle),
            ("PREPARE", PrinterStatus::Printing),
            ("RUNNING", PrinterStatus::Printing),
            ("PAUSE", PrinterStatus::Paused),
            ("FINISH", PrinterStatus::Done),
            ("FAILED", PrinterStatus::NeedsHand),
        ] {
            assert_eq!(
                report(json!({"gcode_state": bambu})).state().status,
                pop,
                "{bambu}"
            );
        }
    }

    #[test]
    fn a_pause_with_an_error_needs_a_hand_and_names_the_code() {
        // Some print error; what each code means is the catalog's (#35).
        let s = report(json!({"gcode_state": "PAUSE", "print_error": 0x0700_8011u64})).state();
        assert_eq!(s.status, PrinterStatus::NeedsHand);
        assert_eq!(
            s.error.as_ref().map(|e| e.raw.as_str()),
            Some("Bambu error 0700_8011")
        );
        assert!(s.held, "the print waits on the printer, to resume there");
    }

    #[test]
    fn a_failed_print_is_not_held() {
        let s = report(json!({"gcode_state": "FAILED", "print_error": 0x0700_8011u64})).state();
        assert_eq!(s.status, PrinterStatus::NeedsHand);
        assert!(!s.held, "a failed print is gone");
        let s = report(json!({"gcode_state": "PAUSE"})).state();
        assert!(!s.held, "a pause without an error does not need a hand");
    }

    #[test]
    fn an_hms_entry_names_the_error_when_there_is_no_print_error() {
        let s = report(json!({"gcode_state": "FAILED", "print_error": 0,
            "hms": [{"attr": 0x0300_0100u64, "code": 0x0001_0007u64}]}))
        .state();
        assert_eq!(
            s.error.as_ref().map(|e| e.raw.as_str()),
            Some("Bambu HMS 0300_0100_0001_0007")
        );
    }

    #[test]
    fn a_print_reads_with_progress_layers_time_left_and_name() {
        let s = report(
            json!({"gcode_state": "RUNNING", "mc_percent": 37, "layer_num": 41,
            "total_layer_num": 120, "mc_remaining_time": 52, "subtask_name": "lamp_shade"}),
        )
        .state();
        assert_eq!(s.progress, Some(0.37));
        let l = s.layer.unwrap();
        assert_eq!((l.current, l.total), (41, Some(120)));
        assert_eq!(s.seconds_left, Some(52 * 60));
        assert_eq!(s.job.unwrap().name, "lamp_shade");
        assert_eq!(s.error, None);
    }

    #[test]
    fn an_idle_printer_shows_nothing_left_over_from_its_last_print() {
        let s = report(
            json!({"gcode_state": "IDLE", "mc_percent": 100, "layer_num": 120,
            "mc_remaining_time": 0, "subtask_name": "lamp_shade", "print_error": 0x0700_8011u64}),
        )
        .state();
        assert_eq!(
            (s.progress, s.layer, s.seconds_left, s.job, s.error),
            (None, None, None, None, None)
        );
    }

    #[test]
    fn a_partial_report_keeps_the_rest() {
        let mut r = report(
            json!({"gcode_state": "RUNNING", "mc_percent": 10, "subtask_name": "lamp_shade"}),
        );
        r.merge(&json!({"print": {"mc_percent": 11}}));
        let s = r.state();
        assert_eq!(s.progress, Some(0.11));
        assert_eq!(s.job.unwrap().name, "lamp_shade");
    }

    #[test]
    fn a_progress_over_100_is_kept_at_100() {
        assert_eq!(
            report(json!({"gcode_state": "RUNNING", "mc_percent": 130}))
                .state()
                .progress,
            Some(1.0)
        );
    }
}
