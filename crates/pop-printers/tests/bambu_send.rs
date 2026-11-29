//! Sending a print to a Bambu printer (#32): the `.gcode.3mf` whole over
//! FTPS, then the chosen plate started over MQTT, against the fake printer.
//!
//! WHAT THIS DOES NOT PROVE: that a real printer answers as the fake does.
//! The fake follows OpenBambuAPI's documentation of `project_file` and of
//! the file server; how a printer without Developer Mode refuses an unsigned
//! command is modelled on community reports, and both shapes are read.

use std::{sync::Arc, time::Duration};

use pop_printers::{
    bambu::{Bambu, BambuSender, LAN_ONLY, MemoryPins},
    driver::{PrintFile, SendError, Sender},
    fakes::bambu::{FakeBambu, Start},
    ftps::{FtpError, Ftps},
};
use serde_json::Value;

const SERIAL: &str = "01S00C123456789";
const CODE: &str = "12345678";

fn printer(fake: &FakeBambu, code: &str, pins: Arc<MemoryPins>) -> Bambu {
    let mut b = Bambu::new(fake.host(), SERIAL, code, pins);
    b.port = fake.port();
    b.ftps_port = fake.ftps_port();
    b.answer_within = Duration::from_secs(5);
    b
}

fn sender(fake: &FakeBambu, code: &str) -> BambuSender {
    BambuSender::new(
        printer(fake, code, Arc::new(MemoryPins::default())),
        Duration::from_millis(1500),
    )
}

fn print(dir: &tempfile::TempDir, plate: u32) -> PrintFile {
    let path = dir.path().join("print");
    // Bigger than one read, so the upload is streamed in parts.
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, bytes).unwrap();
    PrintFile {
        path,
        name: "benchy.gcode.3mf".into(),
        plate,
    }
}

fn starts(fake: &FakeBambu) -> Vec<Value> {
    fake.requests()
        .into_iter()
        .filter(|r| r.pointer("/print/command").and_then(Value::as_str) == Some("project_file"))
        .collect()
}

#[tokio::test]
async fn a_3mf_is_sent_whole_then_its_plate_started_and_it_runs() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    let dir = tempfile::tempdir().unwrap();
    let file = print(&dir, 2);
    let s = sender(&fake, CODE);
    assert!(s.takes_3mf());
    assert_eq!(s.send(file.clone()).await, Ok("benchy.gcode.3mf".into()));
    assert_eq!(
        fake.files()["benchy.gcode.3mf"],
        std::fs::read(&file.path).unwrap()
    );
    assert_eq!(
        fake.ftp_commands(),
        [
            "USER bblp",
            "PASS ****",
            "TYPE I",
            "PBSZ 0",
            "PROT P",
            "PASV",
            "STOR benchy.gcode.3mf",
            "QUIT"
        ]
    );
    let started = starts(&fake);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["print"]["param"], "Metadata/plate_2.gcode");
    assert_eq!(
        started[0]["print"]["url"],
        "file:///sdcard/benchy.gcode.3mf"
    );
    // And it's printing it, by the name POP gave it.
    let mut fleet = pop_printers::fleet::Fleet::new(pop_printers::fleet::Backoff {
        first: Duration::from_millis(50),
        max: Duration::from_millis(200),
        healthy_after: Duration::from_secs(5),
    });
    let b = printer(&fake, CODE, Arc::new(MemoryPins::default()));
    fleet.add(pop_printers::fleet::Printer {
        id: "x1c".into(),
        factory: Arc::new(move || Box::new(b.clone())),
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let st = fleet.states().remove("x1c").unwrap();
        if st.job.as_ref().map(|j| j.name.as_str()) == Some("benchy.gcode.3mf") {
            assert_eq!(st.status, pop_printers::PrinterStatus::Printing);
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never printing it: {st:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_start_refused_says_what_the_printer_needs_and_takes_the_file_back() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    fake.answer_start(Start::Refuse {
        section: "system".into(),
        reason: "mqtt message verify failed".into(),
    });
    let dir = tempfile::tempdir().unwrap();
    let got = sender(&fake, CODE).send(print(&dir, 1)).await;
    assert_eq!(
        got,
        Err(SendError::Refused(format!(
            "the printer refused to start it (mqtt message verify failed). {LAN_ONLY}"
        )))
    );
    assert!(fake.files().is_empty(), "taken back");
    assert!(
        fake.ftp_commands()
            .contains(&"DELE benchy.gcode.3mf".to_owned())
    );
}

#[tokio::test]
async fn a_printer_that_never_answers_the_start_is_said_to_and_the_file_taken_back() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    fake.answer_start(Start::Silent);
    let dir = tempfile::tempdir().unwrap();
    let got = sender(&fake, CODE).send(print(&dir, 1)).await;
    assert_eq!(
        got,
        Err(SendError::Unreachable(format!(
            "the printer didn't say whether it started the print. {LAN_ONLY}"
        )))
    );
    assert_eq!(starts(&fake).len(), 1, "it was asked");
    assert!(fake.files().is_empty(), "taken back");
}

#[tokio::test]
async fn a_wrong_access_code_is_refused_before_anything_is_sent() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    let dir = tempfile::tempdir().unwrap();
    let got = sender(&fake, "00000000").send(print(&dir, 1)).await;
    assert_eq!(
        got,
        Err(SendError::Refused(
            "the printer refused POP's sign-in to its file server: check its LAN access code"
                .into()
        ))
    );
    assert!(fake.files().is_empty());
    assert!(!fake.ftp_commands().iter().any(|c| c.starts_with("STOR")));
    assert!(starts(&fake).is_empty(), "nothing started");
}

#[tokio::test]
async fn a_file_the_printer_wont_take_is_not_started() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    fake.refuse_store(552, "Disk full.");
    let dir = tempfile::tempdir().unwrap();
    let got = sender(&fake, CODE).send(print(&dir, 1)).await;
    assert_eq!(
        got,
        Err(SendError::Refused(
            "the printer wouldn't take the file: 552 Disk full.".into()
        ))
    );
    assert!(starts(&fake).is_empty());
}

#[tokio::test]
async fn an_upload_broken_off_is_taken_back_and_not_started() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    fake.break_upload_after(1000);
    let dir = tempfile::tempdir().unwrap();
    let got = sender(&fake, CODE).send(print(&dir, 1)).await;
    assert!(
        matches!(&got, Err(SendError::Refused(w) | SendError::Unreachable(w)) if w.contains("426")),
        "{got:?}"
    );
    assert!(
        fake.ftp_commands()
            .contains(&"DELE benchy.gcode.3mf".to_owned())
    );
    assert!(fake.files().is_empty(), "the part that came is taken back");
    assert!(starts(&fake).is_empty());
}

#[tokio::test]
async fn a_changed_certificate_is_refused() {
    let fake = FakeBambu::start(SERIAL, CODE).await;
    let pins = Arc::new(MemoryPins::default());
    let dir = tempfile::tempdir().unwrap();
    let s = BambuSender::new(
        printer(&fake, CODE, pins.clone()),
        Duration::from_millis(1500),
    );
    assert!(s.send(print(&dir, 1)).await.is_ok());
    fake.rotate_certificate();
    let got = s.send(print(&dir, 1)).await;
    let Err(SendError::Refused(why)) = got else {
        panic!("{got:?}");
    };
    assert!(
        why.starts_with("the printer's certificate changed"),
        "{why}"
    );
}

/// Trusts anything: for asking the fake as a client that is not POP's.
#[derive(Debug)]
struct Anything(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for Anything {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[tokio::test]
async fn the_fake_refuses_a_data_connection_that_does_not_resume_the_session() {
    // The oracle the upload test leans on: a client that doesn't resume is
    // refused, as the printer's vsftpd refuses it.
    let fake = FakeBambu::start(SERIAL, CODE).await;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anything(provider)))
        .with_no_client_auth();
    tls.resumption = rustls::client::Resumption::disabled();
    let mut ftp = Ftps::sign_in(
        &fake.host(),
        fake.ftps_port(),
        tls,
        "bblp",
        CODE,
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = print(&dir, 1);
    assert_eq!(
        ftp.store(&file.path, &file.name).await,
        Err(FtpError::Refused(
            522,
            "SSL connection failed: session reuse required".into()
        ))
    );
    assert!(fake.files().is_empty());
}
