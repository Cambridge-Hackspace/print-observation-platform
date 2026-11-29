//! A fake Bambu printer (#26): its MQTT broker, over TLS with a self-signed
//! certificate, on a real port.
//!
//! It takes a sign-in as `bblp` with the printer's access code, answers a
//! subscription to `device/<serial>/report`, sends the whole state when asked
//! (`pushall`), and sends what changed when a test changes its printer, as
//! the printers that report partially do. Faults, each as a real printer or a
//! real network can show them: the connection dropped, a report that is not
//! JSON, the access code refused, and a different certificate (a printer
//! replaced, or something pretending to be it).
//!
//! Beside the broker, its file server (#32): FTP over implicit TLS, signed
//! in to as `bblp` with the access code, which keeps what it is sent. As the
//! printer's vsftpd does, it refuses a data connection that doesn't resume
//! the control connection's TLS session. The broker answers the
//! `project_file` command: it starts the print if the file is there, or as
//! a test says, refuses it, or says nothing.

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use bytes::BytesMut;
use rumqttc::{
    ConnAck, ConnectReturnCode, Packet, PingResp, Publish, QoS, SubAck, SubscribeReasonCode,
    mqttbytes::Error as CodecError,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{Map, Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::broadcast,
    task::JoinHandle,
};
use tokio_rustls::TlsAcceptor;

use crate::bambu::fingerprint;

#[derive(Clone)]
enum Push {
    Report(Value),
    Raw(Vec<u8>),
    Drop,
}

struct Shared {
    serial: String,
    access_code: String,
    state: Mutex<Map<String, Value>>,
    acceptor: Mutex<(TlsAcceptor, String)>,
    connections: Mutex<u32>,
    requests: Mutex<Vec<Value>>,
    pushes: broadcast::Sender<Push>,
    /// What its file server holds, by name.
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Every FTP command it was sent, passwords hidden.
    ftp: Mutex<Vec<String>>,
    /// Refuse the next file stored, with this code and words.
    refuse_store: Mutex<Option<(u16, String)>>,
    /// Break off the next upload after this many bytes, keeping them.
    break_upload: Mutex<Option<usize>>,
    start: Mutex<Start>,
}

/// How the broker answers a `project_file` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Start it if the file is there; refuse it if it isn't.
    AsAPrinterDoes,
    /// Refuse it in this section of the report, with this reason, as a
    /// printer not in Developer Mode refuses an unsigned command.
    Refuse { section: String, reason: String },
    /// Say nothing at all.
    Silent,
}

/// A fake Bambu printer, listening until dropped.
pub struct FakeBambu {
    addr: SocketAddr,
    ftps: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
    ftps_task: JoinHandle<()>,
}

impl Drop for FakeBambu {
    fn drop(&mut self) {
        self.task.abort();
        self.ftps_task.abort();
    }
}

/// A fresh self-signed certificate for `serial`, as a TLS acceptor, and its
/// fingerprint.
fn certificate(serial: &str) -> (TlsAcceptor, String) {
    let ck = rcgen::generate_simple_self_signed(vec![serial.to_owned()]).expect("a certificate");
    let der: CertificateDer<'static> = ck.cert.der().clone();
    let fp = fingerprint(der.as_ref());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.key_pair.serialize_der()));
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("protocol versions")
    .with_no_client_auth()
    .with_single_cert(vec![der], key)
    .expect("a server config");
    (TlsAcceptor::from(Arc::new(cfg)), fp)
}

impl FakeBambu {
    /// Start one on a free port, idle.
    pub async fn start(serial: &str, access_code: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let addr = listener.local_addr().expect("its address");
        let shared = Arc::new(Shared {
            serial: serial.to_owned(),
            access_code: access_code.to_owned(),
            state: Mutex::new(
                json!({"gcode_state": "IDLE", "mc_percent": 0, "layer_num": 0, "total_layer_num": 0,
                       "mc_remaining_time": 0, "subtask_name": "", "print_error": 0, "hms": []})
                .as_object()
                .cloned()
                .expect("an object"),
            ),
            acceptor: Mutex::new(certificate(serial)),
            connections: Mutex::new(0),
            requests: Mutex::new(Vec::new()),
            pushes: broadcast::channel(256).0,
            files: Mutex::new(BTreeMap::new()),
            ftp: Mutex::new(Vec::new()),
            refuse_store: Mutex::new(None),
            break_upload: Mutex::new(None),
            start: Mutex::new(Start::AsAPrinterDoes),
        });
        let s = shared.clone();
        let task = tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = s.acceptor.lock().unwrap().0.clone();
                let s = s.clone();
                tokio::spawn(async move {
                    if let Ok(tls) = acceptor.accept(tcp).await {
                        serve(tls, s).await;
                    }
                });
            }
        });
        let ftp_listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let ftps = ftp_listener.local_addr().expect("its address");
        let s = shared.clone();
        let ftps_task = tokio::spawn(async move {
            while let Ok((tcp, _)) = ftp_listener.accept().await {
                let acceptor = s.acceptor.lock().unwrap().0.clone();
                let s = s.clone();
                tokio::spawn(async move {
                    if let Ok(tls) = acceptor.accept(tcp).await {
                        serve_ftp(tls, acceptor, s).await;
                    }
                });
            }
        });
        Self {
            addr,
            ftps,
            shared,
            task,
            ftps_task,
        }
    }

    /// Its file server's port.
    pub fn ftps_port(&self) -> u16 {
        self.ftps.port()
    }

    /// What its file server holds, by name.
    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.shared.files.lock().unwrap().clone()
    }

    /// Every FTP command it was sent, oldest first, with `PASS` hidden.
    pub fn ftp_commands(&self) -> Vec<String> {
        self.shared.ftp.lock().unwrap().clone()
    }

    /// Refuse the next file stored, as a full card does.
    pub fn refuse_store(&self, code: u16, words: &str) {
        *self.shared.refuse_store.lock().unwrap() = Some((code, words.to_owned()));
    }

    /// Break off the next upload after `bytes`, keeping what came, as a
    /// printer losing its connection mid-file does.
    pub fn break_upload_after(&self, bytes: usize) {
        *self.shared.break_upload.lock().unwrap() = Some(bytes);
    }

    /// Answer `project_file` commands so from now on.
    pub fn answer_start(&self, how: Start) {
        *self.shared.start.lock().unwrap() = how;
    }

    pub fn host(&self) -> String {
        self.addr.ip().to_string()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// The fingerprint of the certificate it presents now.
    pub fn fingerprint(&self) -> String {
        self.shared.acceptor.lock().unwrap().1.clone()
    }

    /// How many sign-ins it has accepted.
    pub fn connections(&self) -> u32 {
        *self.shared.connections.lock().unwrap()
    }

    /// Every request a client has published, oldest first.
    pub fn requests(&self) -> Vec<Value> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// Change the printer: these `print` fields replace what it had, and
    /// every subscriber is sent just these, as a partial report.
    pub fn set(&self, fields: Value) {
        if let Some(f) = fields.as_object() {
            let mut st = self.shared.state.lock().unwrap();
            for (k, v) in f {
                st.insert(k.clone(), v.clone());
            }
        }
        let mut print = fields.as_object().cloned().unwrap_or_default();
        print.insert("command".into(), json!("push_status"));
        let _ = self
            .shared
            .pushes
            .send(Push::Report(json!({ "print": print })));
    }

    /// Send every subscriber a report that is not JSON.
    pub fn send_garbage(&self) {
        let _ = self.shared.pushes.send(Push::Raw(b"{not json".to_vec()));
    }

    /// Drop every connection, as a printer switched off does.
    pub fn drop_connections(&self) {
        let _ = self.shared.pushes.send(Push::Drop);
    }

    /// Present a different certificate from the next connection on.
    pub fn rotate_certificate(&self) {
        *self.shared.acceptor.lock().unwrap() = certificate(&self.shared.serial);
    }
}

async fn serve<S>(mut tls: S, s: Arc<Shared>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let report_topic = format!("device/{}/report", s.serial);
    let request_topic = format!("device/{}/request", s.serial);
    let mut pushes = s.pushes.subscribe();
    let mut buf = BytesMut::with_capacity(4096);
    let mut out = BytesMut::new();
    let mut subscribed = false;
    loop {
        // Answer every whole packet read so far.
        loop {
            match Packet::read(&mut buf, 1 << 20) {
                Ok(Packet::Connect(c)) => {
                    let ok = c
                        .login
                        .as_ref()
                        .is_some_and(|l| l.username == "bblp" && l.password == s.access_code);
                    let code = if ok {
                        ConnectReturnCode::Success
                    } else {
                        ConnectReturnCode::BadUserNamePassword
                    };
                    let _ = ConnAck::new(code, false).write(&mut out);
                    if !ok {
                        let _ = tls.write_all(&out).await;
                        return;
                    }
                    *s.connections.lock().unwrap() += 1;
                }
                Ok(Packet::Subscribe(sub)) => {
                    subscribed |= sub.filters.iter().any(|f| f.path == report_topic);
                    let codes = sub
                        .filters
                        .iter()
                        .map(|_| SubscribeReasonCode::Success(QoS::AtMostOnce))
                        .collect();
                    let _ = SubAck::new(sub.pkid, codes).write(&mut out);
                }
                Ok(Packet::Publish(p)) if p.topic == request_topic => {
                    if let Ok(v) = serde_json::from_slice::<Value>(&p.payload) {
                        let pushall = v.pointer("/pushing/command").and_then(Value::as_str)
                            == Some("pushall");
                        if v.pointer("/print/command").and_then(Value::as_str)
                            == Some("project_file")
                        {
                            start(&s, &v["print"]);
                        }
                        s.requests.lock().unwrap().push(v);
                        if pushall && subscribed {
                            let mut full = s.state.lock().unwrap().clone();
                            full.insert("command".into(), json!("push_status"));
                            let body = json!({ "print": full }).to_string();
                            let _ =
                                Publish::new(&report_topic, QoS::AtMostOnce, body).write(&mut out);
                        }
                    }
                }
                Ok(Packet::PingReq) => {
                    let _ = PingResp.write(&mut out);
                }
                Ok(Packet::Disconnect) => return,
                Ok(_) => {}
                Err(CodecError::InsufficientBytes(_)) => break,
                Err(_) => return,
            }
        }
        if !out.is_empty() {
            if tls.write_all(&out).await.is_err() {
                return;
            }
            out.clear();
        }
        tokio::select! {
            n = tls.read_buf(&mut buf) => {
                if !matches!(n, Ok(n) if n > 0) {
                    return;
                }
            }
            p = pushes.recv() => {
                let payload = match p {
                    Ok(Push::Report(v)) if subscribed => v.to_string().into_bytes(),
                    Ok(Push::Report(_)) => continue,
                    Ok(Push::Raw(r)) if subscribed => r,
                    Ok(Push::Raw(_)) => continue,
                    Ok(Push::Drop) | Err(_) => return,
                };
                let _ = Publish::new(&report_topic, QoS::AtMostOnce, payload).write(&mut out);
            }
        }
    }
}

/// Answer a `project_file` command, to every subscriber, as the test said.
fn start(s: &Shared, cmd: &Value) {
    let seq = cmd.get("sequence_id").cloned().unwrap_or(json!(""));
    let how = s.start.lock().unwrap().clone();
    let answer = |section: &str, result: &str, reason: &str| json!({ section: {"command": "project_file", "sequence_id": seq, "result": result, "reason": reason} });
    let push = |v: Value| {
        let _ = s.pushes.send(Push::Report(v));
    };
    match how {
        Start::Silent => {}
        Start::Refuse { section, reason } => push(answer(&section, "FAILED", &reason)),
        Start::AsAPrinterDoes => {
            let url = cmd.get("url").and_then(Value::as_str).unwrap_or_default();
            let name = url.strip_prefix("file:///sdcard/").unwrap_or_default();
            if !s.files.lock().unwrap().contains_key(name) {
                push(answer("print", "FAILED", "file not found"));
                return;
            }
            push(answer("print", "SUCCESS", ""));
            let running = json!({"gcode_state": "RUNNING", "mc_percent": 0, "layer_num": 1,
                "subtask_name": cmd.get("subtask_name").cloned().unwrap_or(json!(name)),
                "gcode_file": cmd.get("param").cloned().unwrap_or(json!(""))});
            {
                let mut st = s.state.lock().unwrap();
                for (k, v) in running.as_object().expect("an object") {
                    st.insert(k.clone(), v.clone());
                }
            }
            let mut print = running.as_object().cloned().expect("an object");
            print.insert("command".into(), json!("push_status"));
            push(json!({ "print": print }));
        }
    }
}

/// One FTP session over implicit TLS.
async fn serve_ftp<S>(tls: S, acceptor: TlsAcceptor, s: Arc<Shared>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::AsyncBufReadExt;
    let mut control = tokio::io::BufReader::new(tls);
    let mut signed_in = false;
    let mut user = false;
    let mut passive: Option<TcpListener> = None;
    macro_rules! say {
        ($($t:tt)*) => {
            if control
                .get_mut()
                .write_all(format!("{}\r\n", format!($($t)*)).as_bytes())
                .await
                .is_err()
            {
                return;
            }
        };
    }
    // A banner on two lines, as vsftpd's can be.
    say!("220-Bambu fake FTP");
    say!("220 ready");
    loop {
        let mut line = String::new();
        match control.read_line(&mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let line = line.trim_end().to_owned();
        let (verb, arg) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        let verb = verb.to_ascii_uppercase();
        s.ftp.lock().unwrap().push(if verb == "PASS" {
            "PASS ****".into()
        } else {
            line.clone()
        });
        match verb.as_str() {
            "USER" => {
                user = arg == "bblp";
                say!("331 Please specify the password.");
            }
            "PASS" => {
                if user && arg == s.access_code {
                    signed_in = true;
                    say!("230 Login successful.");
                } else {
                    say!("530 Login incorrect.");
                }
            }
            "QUIT" => {
                say!("221 Goodbye.");
                return;
            }
            _ if !signed_in => say!("530 Please login with USER and PASS."),
            "TYPE" => say!("200 Switching to Binary mode."),
            "PBSZ" => say!("200 PBSZ set to 0."),
            "PROT" => say!("200 PROT now Private."),
            "PASV" => {
                let l = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
                let port = l.local_addr().expect("its address").port();
                passive = Some(l);
                say!(
                    "227 Entering Passive Mode (127,0,0,1,{},{}).",
                    port / 256,
                    port % 256
                );
            }
            "STOR" => {
                let Some(l) = passive.take() else {
                    say!("425 Use PORT or PASV first.");
                    continue;
                };
                let refused = s.refuse_store.lock().unwrap().take();
                if let Some((code, words)) = refused {
                    say!("{code} {words}");
                    continue;
                }
                say!("150 Ok to send data.");
                let Ok((tcp, _)) = l.accept().await else {
                    say!("425 Failed to establish connection.");
                    continue;
                };
                let Ok(mut data) = acceptor.accept(tcp).await else {
                    say!("522 SSL connection failed.");
                    continue;
                };
                if data.get_ref().1.handshake_kind() != Some(rustls::HandshakeKind::Resumed) {
                    say!("522 SSL connection failed: session reuse required");
                    continue;
                }
                let mut bytes = Vec::new();
                let cut = s.break_upload.lock().unwrap().take();
                if let Some(n) = cut {
                    let mut part = vec![0u8; n];
                    let _ = data.read_exact(&mut part).await;
                    drop(data);
                    s.files.lock().unwrap().insert(arg.to_owned(), part);
                    say!("426 Failure reading network stream.");
                    continue;
                }
                if data.read_to_end(&mut bytes).await.is_err() {
                    say!("426 Failure reading network stream.");
                    continue;
                }
                s.files.lock().unwrap().insert(arg.to_owned(), bytes);
                say!("226 Transfer complete.");
            }
            "DELE" => {
                if s.files.lock().unwrap().remove(arg).is_some() {
                    say!("250 Delete operation successful.");
                } else {
                    say!("550 Delete operation failed.");
                }
            }
            _ => say!("502 Command not implemented."),
        }
    }
}
