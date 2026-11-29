//! What is on each printer's bed (#36), as POP decides it from what each
//! printer reports. tests/run.rs drives the same through a printer's driver
//! and the screens; these walk the rules one report at a time.

use pop_printers::{Job, PrinterState, PrinterStatus};
use pop_server::{audit::Actor, bed::Beds, db};

fn report(status: PrinterStatus, job: Option<&str>) -> PrinterState {
    PrinterState {
        status,
        job: job.map(|name| Job {
            name: name.into(),
            owner: None,
        }),
        ..PrinterState::offline()
    }
}

async fn beds() -> (tempfile::TempDir, sqlx::SqlitePool, Beds) {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let beds = Beds::new(db.clone());
    (dir, db, beds)
}

async fn on(beds: &Beds) -> Option<Option<String>> {
    beds.on_bed("p")
        .await
        .unwrap()
        .map(|b| b.job.map(|j| j.name))
}

#[tokio::test]
async fn what_puts_a_print_on_the_bed_and_what_does_not() {
    use PrinterStatus::*;
    for (reports, want) in [
        // Nothing seen printing: clear.
        (vec![report(Idle, None)], None),
        (vec![report(Offline, None)], None),
        // An error with no print: nothing on the bed.
        (vec![report(NeedsHand, None)], None),
        // A print running, or left by one.
        (vec![report(Printing, Some("a"))], Some(Some("a".into()))),
        (vec![report(Paused, Some("a"))], Some(Some("a".into()))),
        (vec![report(Done, Some("a"))], Some(Some("a".into()))),
        (vec![report(NeedsHand, Some("a"))], Some(Some("a".into()))),
        // A printer that does not name its print still has one.
        (vec![report(Printing, None)], Some(None)),
        // Finished and back to idle: still there.
        (
            vec![
                report(Printing, Some("a")),
                report(Done, Some("a")),
                report(Idle, None),
            ],
            Some(Some("a".into())),
        ),
        // Offline for a while: still there.
        (
            vec![report(Done, Some("a")), report(Offline, None)],
            Some(Some("a".into())),
        ),
        // A new print begun on a bed POP thought taken: someone cleared it.
        (
            vec![report(Done, Some("a")), report(Printing, Some("b"))],
            Some(Some("b".into())),
        ),
    ] {
        let (_dir, _db, beds) = beds().await;
        for r in &reports {
            beds.observe("p", r).await.unwrap();
        }
        assert_eq!(on(&beds).await, want, "{reports:?}");
    }
}

#[tokio::test]
async fn a_cleared_bed_stays_clear_while_the_printer_says_the_same_print_is_done() {
    use PrinterStatus::*;
    let (_dir, db, beds) = beds().await;
    // A print that goes on running is no change, nor is it seen anew.
    assert!(
        beds.observe("p", &report(Printing, Some("a")))
            .await
            .unwrap()
    );
    let since = beds.on_bed("p").await.unwrap().unwrap().since;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert!(
        !beds
            .observe("p", &report(Printing, Some("a")))
            .await
            .unwrap()
    );
    assert!(!beds.observe("p", &report(Paused, Some("a"))).await.unwrap());
    assert_eq!(beds.on_bed("p").await.unwrap().unwrap().since, since);
    assert!(!beds.observe("p", &report(Done, Some("a"))).await.unwrap());
    assert!(
        !beds.observe("p", &report(Done, Some("a"))).await.unwrap(),
        "no change"
    );
    let was = beds
        .clear(
            "p",
            "Voron",
            &Actor {
                id: None,
                name: Some("Sam".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        was.and_then(|b| b.job).map(|j| j.name).as_deref(),
        Some("a")
    );
    for r in [
        report(Done, Some("a")),
        report(NeedsHand, Some("a")),
        report(Idle, None),
    ] {
        assert!(!beds.observe("p", &r).await.unwrap(), "{r:?}");
    }
    assert_eq!(on(&beds).await, None);
    // Kept across a restart: the bed is still clear, and "a" still cleared.
    let again = Beds::new(db.clone());
    assert!(!again.observe("p", &report(Done, Some("a"))).await.unwrap());
    assert_eq!(on(&again).await, None);
    // Another print, done or running, is on the bed.
    assert!(again.observe("p", &report(Done, Some("b"))).await.unwrap());
    assert_eq!(on(&again).await, Some(Some("b".into())));
    let again = Beds::new(db.clone());
    again
        .clear(
            "p",
            "Voron",
            &Actor {
                id: None,
                name: Some("Sam".into()),
            },
        )
        .await
        .unwrap();
    assert!(
        again
            .observe("p", &report(Printing, Some("b")))
            .await
            .unwrap(),
        "the same file, printed again"
    );
    let cleared: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'bed_cleared'")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(
        cleared,
        [
            "Sam cleared Voron's bed of \"a\"",
            "Sam cleared Voron's bed of \"b\""
        ]
    );
}

#[tokio::test]
async fn whose_print_it_is_is_taken_when_it_is_known_after_it_started() {
    // POP sends a print (#45), the printer starts it, and the runner sees it
    // printing before it has read whose it is.
    let (_dir, db, beds) = beds().await;
    assert!(
        beds.observe("p", &report(PrinterStatus::Printing, Some("a")))
            .await
            .unwrap()
    );
    let mut known = report(PrinterStatus::Printing, Some("a"));
    known.job.as_mut().unwrap().owner = Some("Grace".into());
    assert!(
        beds.observe("p", &known).await.unwrap(),
        "now it is someone's"
    );
    let owner = |b: &Beds| {
        let b = b.clone();
        async move { b.on_bed("p").await.unwrap().unwrap().job.unwrap().owner }
    };
    assert_eq!(owner(&beds).await.as_deref(), Some("Grace"));
    assert_eq!(
        owner(&Beds::new(db.clone())).await.as_deref(),
        Some("Grace"),
        "kept"
    );
    // Known, it is not taken away by a report that does not say.
    assert!(
        !beds
            .observe("p", &report(PrinterStatus::Printing, Some("a")))
            .await
            .unwrap()
    );
    assert_eq!(owner(&beds).await.as_deref(), Some("Grace"));
}
