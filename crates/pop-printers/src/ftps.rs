//! Just enough FTP over implicit TLS to put a file on a Bambu printer and
//! take it off again (#32): its own FTP server on port 990, signed in to as
//! `bblp` with the LAN access code.
//!
//! The data connection is TLS too (`PROT P`), and the printer's server asks
//! that it resume the control connection's TLS session, as vsftpd's
//! `require_ssl_reuse` does: both connections use one client config, whose
//! session cache rustls keeps, so the second resumes the first.

use std::{path::Path, sync::Arc, time::Duration};

use rustls::pki_types::ServerName;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, client::TlsStream};

/// Why an FTP exchange failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FtpError {
    /// Unreachable, or not answering as an FTP server does.
    Unreachable(String),
    /// The server said no: its code and words.
    Refused(u16, String),
}

impl std::fmt::Display for FtpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(w) => f.write_str(w),
            Self::Refused(c, w) => write!(f, "{c} {w}"),
        }
    }
}

type Control = BufReader<TlsStream<TcpStream>>;

/// A signed-in FTPS session.
pub struct Ftps {
    control: Control,
    connector: TlsConnector,
    host: String,
    name: ServerName<'static>,
    within: Duration,
}

fn lost(e: impl std::fmt::Display) -> FtpError {
    FtpError::Unreachable(format!("its file server: {e}"))
}

impl Ftps {
    /// Connect to `host`:`port` over TLS as `tls` says, and sign in.
    pub async fn sign_in(
        host: &str,
        port: u16,
        tls: rustls::ClientConfig,
        user: &str,
        password: &str,
        within: Duration,
    ) -> Result<Self, FtpError> {
        let connector = TlsConnector::from(Arc::new(tls));
        // The printer's certificate names no host POP knows it by; the
        // pin, not the name, is what is trusted.
        let name = ServerName::try_from(host.to_owned())
            .unwrap_or_else(|_| ServerName::try_from("printer").expect("a name"));
        let tcp = tokio::time::timeout(within, TcpStream::connect((host, port)))
            .await
            .map_err(|_| lost("it did not answer"))?
            .map_err(lost)?;
        let tls = tokio::time::timeout(within, connector.connect(name.clone(), tcp))
            .await
            .map_err(|_| lost("it did not finish the TLS handshake"))?
            .map_err(lost)?;
        let mut s = Self {
            control: BufReader::new(tls),
            connector,
            host: host.to_owned(),
            name,
            within,
        };
        s.expect(&[220]).await?;
        s.command(&format!("USER {user}"), &[331, 230]).await?;
        s.command(&format!("PASS {password}"), &[230]).await?;
        s.command("TYPE I", &[200]).await?;
        s.command("PBSZ 0", &[200]).await?;
        s.command("PROT P", &[200]).await?;
        Ok(s)
    }

    /// Read one reply: its code and words, a multi-line one whole.
    async fn reply(&mut self) -> Result<(u16, String), FtpError> {
        let mut line = String::new();
        let n = tokio::time::timeout(self.within, self.control.read_line(&mut line))
            .await
            .map_err(|_| lost("it stopped answering"))?
            .map_err(lost)?;
        if n == 0 {
            return Err(lost("it closed the connection"));
        }
        let code: u16 = line
            .get(..3)
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| lost(format!("an answer FTP doesn't give: {:?}", line.trim_end())))?;
        let mut words = line.get(4..).unwrap_or_default().trim_end().to_owned();
        if line.as_bytes().get(3) == Some(&b'-') {
            // Multi-line: until "<code> ".
            let end = format!("{code} ");
            loop {
                let mut more = String::new();
                let n = tokio::time::timeout(self.within, self.control.read_line(&mut more))
                    .await
                    .map_err(|_| lost("it stopped answering"))?
                    .map_err(lost)?;
                if n == 0 {
                    return Err(lost("it closed the connection"));
                }
                if let Some(last) = more.strip_prefix(&end) {
                    words = last.trim_end().to_owned();
                    break;
                }
            }
        }
        Ok((code, words))
    }

    async fn expect(&mut self, ok: &[u16]) -> Result<(u16, String), FtpError> {
        let (code, words) = self.reply().await?;
        if ok.contains(&code) {
            Ok((code, words))
        } else {
            Err(FtpError::Refused(code, words))
        }
    }

    async fn command(&mut self, line: &str, ok: &[u16]) -> Result<(u16, String), FtpError> {
        let w = self.control.get_mut();
        w.write_all(format!("{line}\r\n").as_bytes())
            .await
            .map_err(lost)?;
        w.flush().await.map_err(lost)?;
        self.expect(ok).await
    }

    /// Open a passive data connection: TCP only, until the server has
    /// answered the command it is for.
    async fn passive(&mut self) -> Result<TcpStream, FtpError> {
        let (_, words) = self.command("PASV", &[227]).await?;
        let port = pasv_port(&words)
            .ok_or_else(|| lost(format!("a PASV answer it can't read: {words}")))?;
        // The address in the answer is ignored: a printer behind NAT, or one
        // that names an address of its own, is reached where it was.
        tokio::time::timeout(self.within, TcpStream::connect((self.host.as_str(), port)))
            .await
            .map_err(|_| lost("its data connection did not answer"))?
            .map_err(lost)
    }

    /// Put the file at `path` on the server as `name`. As FTP clients do:
    /// connect, send `STOR`, and once the server says to go ahead, TLS over
    /// the data connection, resuming the session.
    pub async fn store(&mut self, path: &Path, name: &str) -> Result<(), FtpError> {
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|e| FtpError::Unreachable(format!("POP couldn't read the print: {e}")))?;
        let tcp = self.passive().await?;
        self.command(&format!("STOR {name}"), &[125, 150]).await?;
        let handshake =
            tokio::time::timeout(self.within, self.connector.connect(self.name.clone(), tcp)).await;
        let mut data = match handshake {
            Ok(Ok(d)) => d,
            // Refused at the handshake: the server says why on the control
            // connection, as vsftpd does for a session not resumed.
            _ => {
                return Err(self.expect(&[]).await.err().unwrap_or_else(|| {
                    lost("its data connection did not finish the TLS handshake")
                }));
            }
        };
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = file
                .read(&mut buf)
                .await
                .map_err(|e| FtpError::Unreachable(format!("POP couldn't read the print: {e}")))?;
            if n == 0 {
                break;
            }
            if data.write_all(&buf[..n]).await.is_err() {
                // The server ended it: it says why on the control connection.
                return Err(self
                    .expect(&[])
                    .await
                    .err()
                    .unwrap_or_else(|| lost("it dropped the upload")));
            }
        }
        // A clean TLS close, so the server knows the file is whole. If the
        // server ended it first, it says why on the control connection.
        let _ = data.shutdown().await;
        // Then read it to its end before letting it go: what the server sent
        // and POP didn't read (TLS session tickets) would otherwise make
        // Linux reset the connection rather than close it, and the server
        // take the file as broken off.
        let mut rest = Vec::new();
        let _ = tokio::time::timeout(self.within, data.read_to_end(&mut rest)).await;
        drop(data);
        self.expect(&[226, 250]).await?;
        Ok(())
    }

    /// Take `name` off the server.
    pub async fn delete(&mut self, name: &str) -> Result<(), FtpError> {
        self.command(&format!("DELE {name}"), &[250])
            .await
            .map(|_| ())
    }

    /// Say goodbye; an answer or none, the session is over.
    pub async fn quit(mut self) {
        let _ = self.command("QUIT", &[221]).await;
    }
}

/// The port in a `227 Entering Passive Mode (h1,h2,h3,h4,p1,p2)` answer.
pub fn pasv_port(words: &str) -> Option<u16> {
    let inside = words.split_once('(')?.1.split_once(')')?.0;
    let n: Vec<u16> = inside
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [_, _, _, _, hi, lo] = n[..] else {
        return None;
    };
    if hi > 255 || lo > 255 {
        return None;
    }
    Some(hi * 256 + lo)
}

#[cfg(test)]
mod tests {
    use super::pasv_port;

    #[test]
    fn a_pasv_answer_gives_its_port() {
        assert_eq!(
            pasv_port("Entering Passive Mode (192,168,1,40,195,80)."),
            Some(50000)
        );
        assert_eq!(pasv_port("Entering Passive Mode (10,0,0,1,0,21)"), Some(21));
        for bad in [
            "Entering Passive Mode",
            "(1,2,3,4,5)",
            "(1,2,3,4,256,1)",
            "(a,b,c,d,e,f)",
        ] {
            assert_eq!(pasv_port(bad), None, "{bad}");
        }
    }
}
