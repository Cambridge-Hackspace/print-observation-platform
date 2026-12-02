//! A fake Marlin printer on a USB port (#34), over a pipe.
//!
//! It greets with `start`, and checks every numbered line as Marlin does:
//! the checksum, and that its number is the last one's plus one. A line
//! that fails either is refused and asked for again (`Resend:`), and runs
//! only once it arrives whole and in order, so a host that skips or repeats
//! a line is caught by what it ran. Faults, each once, by line number: a
//! line arriving corrupted, a line lost on the way, an `ok` lost on the way
//! back, a long `busy`, a firmware error that halts it, and a pause asked of
//! the host.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::marlin::{Link, Opener};

#[derive(Default)]
struct Faults {
    corrupt: HashSet<u64>,
    lose: HashSet<u64>,
    lose_ok: HashSet<u64>,
    busy: HashMap<u64, u32>,
    halt: Option<(u64, String)>,
    pause: Option<u64>,
    silent_from: Option<u64>,
}

#[derive(Default)]
struct Shared {
    /// What it ran, in order: each command once it was taken.
    ran: Mutex<Vec<String>>,
    /// Every line it was sent, as sent.
    received: Mutex<Vec<String>>,
    faults: Mutex<Faults>,
}

/// A fake Marlin printer.
#[derive(Clone, Default)]
pub struct FakeMarlin {
    shared: Arc<Shared>,
}

fn sum(body: &str) -> u8 {
    body.bytes().fold(0u8, |a, b| a ^ b)
}

impl FakeMarlin {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a fresh connection to it each time, as a USB port reopened
    /// does: the printer resets, and its line count with it.
    pub fn opener(&self) -> Opener {
        let me = self.clone();
        Arc::new(move || {
            let me = me.clone();
            Box::pin(async move {
                let (host, printer) = tokio::io::duplex(64 * 1024);
                tokio::spawn(me.serve(printer));
                Ok(Box::new(host) as Box<dyn Link>)
            })
        })
    }

    /// Every command it ran, oldest first.
    pub fn ran(&self) -> Vec<String> {
        self.shared.ran.lock().unwrap().clone()
    }

    /// Every line it was sent, oldest first.
    pub fn received(&self) -> Vec<String> {
        self.shared.received.lock().unwrap().clone()
    }

    /// How many times line `n` was sent.
    pub fn sent_times(&self, n: u64) -> usize {
        let p = format!("N{n} ");
        self.received().iter().filter(|l| l.starts_with(&p)).count()
    }

    /// Line `n` arrives corrupted, once.
    pub fn corrupt(&self, n: u64) {
        self.shared.faults.lock().unwrap().corrupt.insert(n);
    }

    /// Line `n` never arrives, once.
    pub fn lose(&self, n: u64) {
        self.shared.faults.lock().unwrap().lose.insert(n);
    }

    /// Line `n` runs, but its `ok` never reaches the host, once.
    pub fn lose_ok(&self, n: u64) {
        self.shared.faults.lock().unwrap().lose_ok.insert(n);
    }

    /// Line `n` takes a while: `times` busy messages before its ok.
    pub fn busy(&self, n: u64, times: u32) {
        self.shared.faults.lock().unwrap().busy.insert(n, times);
    }

    /// Line `n` halts it with `words`.
    pub fn halt_at(&self, n: u64, words: &str) {
        self.shared.faults.lock().unwrap().halt = Some((n, words.to_owned()));
    }

    /// From line `n` on, nothing it is sent arrives, on any connection.
    pub fn silent_from(&self, n: u64) {
        self.shared.faults.lock().unwrap().silent_from = Some(n);
    }

    /// After line `n`, it asks the host to pause.
    pub fn pause_at(&self, n: u64) {
        self.shared.faults.lock().unwrap().pause = Some(n);
    }

    async fn serve(self, pipe: tokio::io::DuplexStream) {
        let (read, mut write) = tokio::io::split(pipe);
        let mut read = BufReader::new(read);
        macro_rules! say {
            ($($t:tt)*) => {
                if write.write_all(format!("{}\n", format!($($t)*)).as_bytes()).await.is_err() {
                    return;
                }
            };
        }
        say!("start");
        let mut last = 0u64;
        let mut halted = false;
        loop {
            let mut line = String::new();
            match read.read_line(&mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let line = line.trim_end().to_owned();
            self.shared.received.lock().unwrap().push(line.clone());
            if halted {
                continue;
            }
            // Unnumbered: run it as it is.
            let Some(numbered) = line.strip_prefix('N') else {
                self.shared.ran.lock().unwrap().push(line);
                say!("ok");
                continue;
            };
            let Some((body, given)) = line.rsplit_once('*') else {
                say!("Error:No Checksum with line number, Last Line: {last}");
                say!("Resend: {}", last + 1);
                say!("ok");
                continue;
            };
            let (n, cmd) = numbered.split_once(' ').unwrap_or((numbered, ""));
            let n: u64 = n.parse().unwrap_or(u64::MAX);
            let cmd = cmd.split_once('*').map_or(cmd, |c| c.0).to_owned();
            let (corrupt, lose) = {
                let mut f = self.shared.faults.lock().unwrap();
                let silent = f
                    .silent_from
                    .is_some_and(|s| n >= s && n != u64::MAX && !cmd.starts_with("M110"));
                (f.corrupt.remove(&n), f.lose.remove(&n) || silent)
            };
            if lose {
                continue;
            }
            if corrupt || given.parse::<u8>().ok() != Some(sum(body)) {
                say!("Error:checksum mismatch, Last Line: {last}");
                say!("Resend: {}", last + 1);
                say!("ok");
                continue;
            }
            if let Some(to) = cmd
                .strip_prefix("M110 N")
                .and_then(|v| v.trim().parse().ok())
            {
                last = to;
                say!("ok");
                continue;
            }
            if n != last + 1 {
                say!("Error:Line Number is not Last Line Number+1, Last Line: {last}");
                say!("Resend: {}", last + 1);
                say!("ok");
                continue;
            }
            last = n;
            if cmd == "M115" {
                say!(
                    "FIRMWARE_NAME:Marlin 2.1.2.4 (fake) SOURCE_CODE_URL:github.com/MarlinFirmware/Marlin PROTOCOL_VERSION:1.0 MACHINE_TYPE:Fake"
                );
                say!("Cap:EMERGENCY_PARSER:1");
                say!("Cap:AUTOREPORT_TEMP:1");
                say!("ok");
                continue;
            }
            self.shared.ran.lock().unwrap().push(cmd);
            let (halt, pause, busy, lose_ok) = {
                let mut f = self.shared.faults.lock().unwrap();
                let halt = f.halt.take_if(|(at, _)| *at == n).map(|(_, w)| w);
                let pause = f.pause.take_if(|at| *at == n).is_some();
                (halt, pause, f.busy.remove(&n), f.lose_ok.remove(&n))
            };
            if let Some(words) = halt {
                say!("Error:{words}");
                say!("Error:Printer halted. kill() called!");
                halted = true;
                continue;
            }
            if let Some(times) = busy {
                for _ in 0..times {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    say!("echo:busy: processing");
                }
            }
            if pause {
                say!("//action:pause");
            }
            if !lose_ok {
                say!("ok");
            }
        }
    }
}
