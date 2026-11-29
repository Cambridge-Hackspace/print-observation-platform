//! A Marlin printer on USB (#34): POP streams the G-code itself, against the
//! fake printer, through every fault the wire can bring.
//!
//! WHAT THIS DOES NOT PROVE: that a real port opens and runs at speed, or
//! that every Marlin build answers as the fake does. The fake checks lines
//! as Marlin's `GCodeQueue` does; tokio-serial opens the port, untested here.

use std::{sync::Arc, time::Duration};

use pop_printers::{
    PrinterState, PrinterStatus,
    driver::{PrintFile, SendError, Sender},
    fakes::marlin::FakeMarlin,
    fleet::{Backoff, Fleet, Printer},
    marlin::{UsbSerial, numbered},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct Rig {
    fake: FakeMarlin,
    fleet: Fleet,
    _dir: tempfile::TempDir,
}

fn file(dir: &tempfile::TempDir, lines: usize) -> (PrintFile, Vec<String>) {
    let commands: Vec<String> = (1..=lines)
        .map(|i| format!("G1 X{i} Y{} E0.{i}", i * 2))
        .collect();
    let mut text = String::from("; sliced by a test\n");
    for c in &commands {
        text.push_str(&format!("{c} ; move\n\n"));
    }
    let path = dir.path().join("print.gcode");
    std::fs::write(&path, text).unwrap();
    (
        PrintFile {
            path,
            name: "print.gcode".into(),
            plate: 1,
        },
        commands,
    )
}

async fn rig(device: &str) -> Rig {
    let fake = FakeMarlin::new();
    let mut fleet = Fleet::new(Backoff {
        first: Duration::from_millis(50),
        max: Duration::from_millis(200),
        healthy_after: Duration::from_secs(5),
    });
    let (open, dev) = (fake.opener(), device.to_owned());
    fleet.add(Printer {
        id: "ender".into(),
        factory: Arc::new(move || {
            let mut u = UsbSerial::new(dev.clone(), open.clone());
            u.stall_after = Duration::from_millis(200);
            u.answer_within = Duration::from_secs(2);
            Box::new(u)
        }),
    });
    let r = Rig {
        fake,
        fleet,
        _dir: tempfile::tempdir().unwrap(),
    };
    r.until("connected", |s| s.status == PrinterStatus::Idle)
        .await;
    r
}

impl Rig {
    async fn until(&self, what: &str, ok: impl Fn(&PrinterState) -> bool) -> PrinterState {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let s = self.fleet.states().remove("ender").unwrap();
            if ok(&s) {
                return s;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "never {what}: {s:?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn sender(&self) -> Box<dyn Sender> {
        self.fleet.sender("ender").unwrap()
    }

    /// What it ran of the print: all but the host's own M115.
    fn ran(&self) -> Vec<String> {
        self.fake
            .ran()
            .into_iter()
            .filter(|c| c != "M115")
            .collect()
    }
}

#[tokio::test]
async fn every_line_runs_once_in_order_through_every_fault_the_wire_brings() {
    let r = rig("/dev/fake-faults").await;
    let (print, commands) = file(&r._dir, 120);
    r.fake.corrupt(5);
    r.fake.lose(20);
    r.fake.lose_ok(40);
    r.fake.busy(60, 8);
    r.fake.corrupt(61);
    r.fake.lose(119);
    assert_eq!(r.sender().send(print).await, Ok("print.gcode".into()));
    let done = r.until("done", |s| s.status == PrinterStatus::Done).await;
    assert_eq!(done.progress, Some(1.0));
    assert_eq!(done.job.unwrap().name, "print.gcode");
    // Neither skipped nor run twice: what it ran is the file's commands.
    assert_eq!(r.ran(), commands);
    // And the faults were met, not missed: each faulted line went again.
    for n in [5, 20, 40, 61, 119] {
        assert!(
            r.fake.sent_times(n) >= 2,
            "line {n} sent {} times",
            r.fake.sent_times(n)
        );
    }
    // A long move says it's busy: its line isn't sent again.
    assert_eq!(r.fake.sent_times(60), 1);
}

#[tokio::test]
async fn progress_is_how_much_of_the_file_has_run() {
    let r = rig("/dev/fake-progress").await;
    let (print, _) = file(&r._dir, 40);
    r.fake.busy(20, 10);
    r.sender().send(print).await.unwrap();
    let s = r
        .until("partway", |s| {
            s.status == PrinterStatus::Printing && s.progress.is_some_and(|p| p > 0.3)
        })
        .await;
    assert!(s.progress.unwrap() < 0.7, "{s:?}");
    r.until("done", |s| s.status == PrinterStatus::Done).await;
}

#[tokio::test]
async fn its_place_in_the_file_is_where_the_last_line_done_ends() {
    let r = rig("/dev/fake-position").await;
    let (print, commands) = file(&r._dir, 40);
    let text = std::fs::read_to_string(&print.path).unwrap();
    // Where each command's line ends, comment and all, read here: the blank
    // line after each is not part of it.
    let ends: Vec<u64> = text
        .match_indices(" ; move\n")
        .map(|(i, m)| (i + m.len()) as u64)
        .collect();
    assert_eq!(ends.len(), 40);
    r.fake.busy(20, 10);
    r.sender().send(print).await.unwrap();
    let s = r
        .until("partway", |s| {
            s.status == PrinterStatus::Printing && s.position.is_some_and(|p| p > 0)
        })
        .await;
    let at = s.position.unwrap();
    let k = ends
        .iter()
        .position(|&e| e == at)
        .unwrap_or_else(|| panic!("{at} ends no line"))
        + 1;
    // As far as its progress says: k commands done.
    let total: usize = commands.iter().map(String::len).sum();
    let done: usize = commands[..k].iter().map(String::len).sum();
    assert_eq!(s.progress, Some(done as f32 / total as f32), "{k} done");
    let s = r.until("done", |s| s.status == PrinterStatus::Done).await;
    assert_eq!(s.position, Some(ends[39]));
}

#[tokio::test]
async fn a_firmware_error_stops_the_print_and_needs_a_hand() {
    let r = rig("/dev/fake-halt").await;
    let (print, commands) = file(&r._dir, 80);
    r.fake
        .halt_at(30, "Thermal Runaway, system stopped! Heater_ID: 0");
    r.sender().send(print).await.unwrap();
    let s = r
        .until("needing a hand", |s| s.status == PrinterStatus::NeedsHand)
        .await;
    assert!(!s.held, "halted: the print has stopped");
    assert_eq!(
        s.error.unwrap().raw,
        "Thermal Runaway, system stopped! Heater_ID: 0"
    );
    assert_eq!(r.ran(), commands[..30]);
    // Nothing more is sent to run, given time.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(r.ran(), commands[..30]);
    assert_eq!(r.fake.sent_times(31), 0);
    // And a second print isn't taken while it needs a hand.
    let (again, _) = file(&r._dir, 3);
    assert_eq!(
        r.sender().send(again).await,
        Err(SendError::Refused("The printer needs a hand first.".into()))
    );
}

#[tokio::test]
async fn a_pause_the_printer_asks_for_keeps_its_place() {
    let r = rig("/dev/fake-pause").await;
    let (print, commands) = file(&r._dir, 80);
    r.fake.pause_at(50);
    r.sender().send(print).await.unwrap();
    let s = r
        .until("paused", |s| s.status == PrinterStatus::NeedsHand)
        .await;
    assert!(s.held, "its place is kept");
    assert!(
        s.progress.unwrap() > 0.5 && s.progress.unwrap() < 0.7,
        "{s:?}"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.ran(), commands[..50]);
}

#[tokio::test]
async fn a_printer_pop_isnt_connected_to_is_said_so() {
    let fake = FakeMarlin::new();
    let u = UsbSerial::new("/dev/nothing-here", fake.opener());
    let dir = tempfile::tempdir().unwrap();
    let (print, _) = file(&dir, 2);
    use pop_printers::Driver;
    assert_eq!(
        u.sender().unwrap().send(print).await,
        Err(SendError::Unreachable(
            "POP isn't connected to the printer on /dev/nothing-here".into()
        ))
    );
}

#[tokio::test]
async fn the_fake_catches_a_host_that_skips_or_repeats_a_line() {
    // The oracle the stream tests lean on, fed what a broken host sends.
    let fake = FakeMarlin::new();
    let link = (fake.opener())().await.unwrap();
    let (read, mut write) = tokio::io::split(link);
    let mut read = BufReader::new(read);
    let mut said = Vec::new();
    for line in [
        numbered(0, "M110 N0"),
        numbered(1, "G1 X1"),
        numbered(3, "G1 X3"), // skips 2
        numbered(2, "G1 X2"),
        numbered(2, "G1 X2"),    // again
        "N3 G1 X3*0".to_owned(), // a wrong checksum
    ] {
        write
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }
    // A fake that stops answering fails here, not by hanging.
    let heard = tokio::time::timeout(Duration::from_secs(5), async {
        while said.len() < 12 {
            let mut l = String::new();
            read.read_line(&mut l).await.unwrap();
            said.push(l.trim().to_owned());
        }
    })
    .await;
    assert!(heard.is_ok(), "the fake answered only {said:?}");
    assert_eq!(
        fake.ran(),
        ["G1 X1", "G1 X2"],
        "neither the skip nor the repeat ran"
    );
    assert!(said.contains(&"Resend: 2".to_owned()), "{said:?}");
    assert!(said.contains(&"Resend: 3".to_owned()), "{said:?}");
    assert!(
        said.iter()
            .any(|l| l.starts_with("Error:checksum mismatch")),
        "{said:?}"
    );
}

#[tokio::test]
async fn a_printer_that_falls_silent_is_given_up_on_after_its_tries() {
    let r = rig("/dev/fake-silent").await;
    let (print, commands) = file(&r._dir, 20);
    r.fake.silent_from(6);
    r.sender().send(print).await.unwrap();
    // Sent once, then again at each of its five silences but the last, then
    // given up: the print isn't sent on.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while r.fake.sent_times(6) < 5 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "sent {}",
            r.fake.sent_times(6)
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(r.fake.sent_times(6), 5);
    assert_eq!(r.ran(), commands[..5]);
    // And POP connects again, with no print running.
    let s = r
        .until("connected again", |s| s.status == PrinterStatus::Idle)
        .await;
    assert_eq!(s.job, None);
}

#[tokio::test]
async fn silences_apart_are_each_forgiven_not_added_up() {
    let r = rig("/dev/fake-gaps").await;
    let (print, commands) = file(&r._dir, 40);
    // One silence each, as many as the tries it's given in a row, and more:
    // none is a printer gone quiet.
    for n in [3, 9, 15, 21, 27, 33] {
        r.fake.lose(n);
    }
    r.sender().send(print).await.unwrap();
    r.until("done", |s| s.status == PrinterStatus::Done).await;
    assert_eq!(r.ran(), commands);
    for n in [3, 9, 15, 21, 27, 33] {
        assert_eq!(r.fake.sent_times(n), 2, "line {n}");
    }
}
