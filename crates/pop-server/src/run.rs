//! Running the tower's printers (#49): every printer added to the tower (#23)
//! that BAM! still has in use, with its fields right (#21), runs in the fleet
//! (#25), and every screen is sent the tower's printers whenever one changes.
//!
//! The set is worked out again whenever BAM!'s view changes (#22) or an admin
//! decides about a printer. A printer whose settings change in BAM! gets a
//! fresh driver; one archived, declined, or whose fields go wrong leaves the
//! fleet. A printer POP has no driver for yet is listed, offline, so the
//! tower does not pretend it is not there.

use std::{collections::BTreeMap, sync::Arc};

use pop_integrations::{
    printers::{Connection, FieldMap, PrinterConfig, printer_from},
    sync::View,
};
use pop_printers::{
    Driver, Fleet, PrinterState,
    bambu::{Bambu, PinStore},
    fleet::{Backoff, Factory, Printer},
    moonraker::Moonraker,
    octoprint::OctoPrint,
    prusalink::PrusaLink,
};
use sqlx::SqlitePool;
use tokio::{
    sync::{Notify, broadcast::error::RecvError, watch},
    task::JoinHandle,
};

use crate::{
    api::{ServerEvent, TowerPrinter, TowerState},
    events::Events,
    secrets::Secrets,
};

/// What the runner needs.
pub struct Runner {
    pub db: SqlitePool,
    pub secrets: Secrets,
    pub fields: FieldMap,
    pub view: watch::Receiver<View>,
    pub events: Events,
    /// Notified when an admin decides about a printer.
    pub decided: Arc<Notify>,
    pub pins: Arc<dyn PinStore>,
    pub backoff: Backoff,
    /// Told the cameras of the printers that run (#66); none when POP has
    /// no go2rtc, and then no printer reads as having a camera.
    pub cameras: Option<watch::Sender<crate::cameras::Wanted>>,
    /// What is on each bed (#36): the runner tells it what each printer
    /// reports, and screens are sent what it says.
    pub beds: crate::bed::Beds,
    /// The drivers of the printers that run, for sending a print (#45).
    pub senders: Senders,
    /// Told when a print is sent (#45): whose it is is read again.
    pub sent: Arc<Notify>,
    /// Who waits for which printer (#46), sent to screens with it.
    pub lines: crate::line::Lines,
    /// Where sends' drawings are kept (#95), when POP keeps files.
    pub files_dir: Option<std::path::PathBuf>,
}

/// How to make each running printer's driver, by id, for sending it a print
/// (#45): kept as the runner runs them.
#[derive(Clone, Default)]
pub struct Senders(Arc<std::sync::Mutex<BTreeMap<String, Factory>>>);

impl Senders {
    /// What sends printer `id` a print, if it runs and its driver can.
    pub fn sender(&self, id: &str) -> Option<Box<dyn pop_printers::Sender>> {
        let factory = self.0.lock().unwrap().get(id).cloned()?;
        factory().sender()
    }

    /// Run `id` with `factory`, as a test's fleet does.
    pub fn set(&self, id: &str, factory: Option<Factory>) {
        let mut m = self.0.lock().unwrap();
        match factory {
            Some(f) => m.insert(id.to_owned(), f),
            None => m.remove(id),
        };
    }
}

/// A printer as it runs: its settings, and the access code it was given.
#[derive(PartialEq)]
struct Running {
    config: PrinterConfig,
    access_code: Option<String>,
    /// The login POP keeps for its camera, if any (#150).
    camera_login: Option<crate::secrets::CameraLogin>,
    /// The login POP keeps for its own host, if any, for its address now
    /// (#29, #30).
    printer_login: Option<pop_printers::Login>,
    watched: bool,
}

/// The driver for a printer, if POP has one for how it connects.
fn factory(
    connection: &Connection,
    access_code: Option<&str>,
    login: Option<&pop_printers::Login>,
    pins: &Arc<dyn PinStore>,
) -> Option<Factory> {
    let login = login.cloned();
    match connection.clone() {
        Connection::Moonraker { url } => Some(Arc::new(move || {
            Box::new(Moonraker::new(url.clone(), None)) as Box<dyn Driver>
        })),
        Connection::Bambu { host, serial } => {
            let code = access_code?.to_owned();
            let pins = pins.clone();
            Some(Arc::new(move || {
                Box::new(Bambu::new(
                    host.clone(),
                    serial.clone(),
                    code.clone(),
                    pins.clone(),
                )) as Box<dyn Driver>
            }))
        }
        Connection::OctoPrint { url } => {
            // OctoPrint's login is its API key; a user and password is not.
            let key = match login {
                Some(pop_printers::Login::ApiKey(k)) => Some(k),
                _ => None,
            };
            Some(Arc::new(move || {
                Box::new(OctoPrint::new(url.clone(), key.clone())) as Box<dyn Driver>
            }))
        }
        Connection::PrusaLink { url } => Some(Arc::new(move || {
            Box::new(PrusaLink::new(url.clone(), login.clone())) as Box<dyn Driver>
        })),
        // On the kiosk box's USB port (#34): POP is its print host.
        Connection::UsbSerial { device } => match pop_printers::marlin::device_and_baud(&device) {
            Ok((path, baud)) => Some(Arc::new(move || {
                Box::new(pop_printers::marlin::UsbSerial::new(
                    device.clone(),
                    pop_printers::marlin::serial(path.clone(), baud),
                )) as Box<dyn Driver>
            })),
            Err(e) => {
                tracing::error!("{e}");
                None
            }
        },
    }
}

/// Start running the tower's printers. The receiver has them as every screen
/// is sent them.
pub fn spawn(r: Runner) -> (watch::Receiver<Vec<TowerPrinter>>, JoinHandle<()>) {
    let (tx, rx) = watch::channel(Vec::new());
    (rx, tokio::spawn(run(r, tx)))
}

async fn run(mut r: Runner, tx: watch::Sender<Vec<TowerPrinter>>) {
    let mut fleet = Fleet::new(r.backoff);
    let mut updates = fleet.updates();
    let mut running: BTreeMap<String, Running> = BTreeMap::new();
    r.view.mark_changed();
    let owners = || async {
        crate::send::owners(&r.db).await.unwrap_or_else(|e| {
            tracing::error!("whose prints the printers are on: {e}");
            BTreeMap::new()
        })
    };
    let mut sent = owners().await;
    // The drawings of the prints last sent (#95).
    let last_sends = || async {
        crate::drawings::last_sends(&r.db)
            .await
            .unwrap_or_else(|e| {
                tracing::error!("the prints last sent: {e}");
                BTreeMap::new()
            })
    };
    let mut sends = last_sends().await;
    let mut drawings = crate::drawings::Drawings::default();
    drawings.sent(r.files_dir.as_deref(), &sends).await;
    // A printer standing still says nothing: this notices it (#95).
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let shown = || async {
        r.lines.shown().await.unwrap_or_else(|e| {
            tracing::error!("who waits for the printers: {e}");
            BTreeMap::new()
        })
    };
    let mut lines = shown().await;
    loop {
        tokio::select! {
            () = r.sent.notified() => {
                sent = owners().await;
                sends = last_sends().await;
                drawings.sent(r.files_dir.as_deref(), &sends).await;
            }
            _ = tick.tick() => {}
            () = r.lines.changed.notified() => lines = shown().await,
            changed = r.view.changed() => {
                if changed.is_err() {
                    return;
                }
                reconcile(&r, &mut fleet, &mut running).await;
            }
            () = r.decided.notified() => reconcile(&r, &mut fleet, &mut running).await,
            () = r.beds.cleared.notified() => {}
            u = updates.recv() => match u {
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
        }
        let on_beds = beds(&r.db, &r.beds, &fleet, &running, &sent).await;
        let at = std::time::Instant::now();
        let drawn: BTreeMap<String, crate::api::DrawingNow> = running
            .keys()
            .filter_map(|id| {
                let state = fleet.state(id)?;
                let sent_as = sends.get(id).map(|(_, n)| n.as_str());
                Some((id.clone(), drawings.now(id, sent_as, &state, at)?))
            })
            .collect();
        publish(
            &r.events,
            &tx,
            &fleet,
            &running,
            &Known {
                on_beds: &on_beds,
                sent: &sent,
                lines: &lines,
                drawn: &drawn,
            },
            r.cameras.is_some(),
        );
        if let Some(tx) = &r.cameras {
            cameras(tx, &running);
        }
    }
}

/// Make the fleet what it should be.
async fn reconcile(r: &Runner, fleet: &mut Fleet, running: &mut BTreeMap<String, Running>) {
    let view = r.view.borrow().clone();
    let decided = match crate::tower::states(&r.db).await {
        Ok(d) => d,
        Err(e) => {
            tracing::error!("reading which printers the tower runs: {e}");
            return;
        }
    };
    let held = Secrets::with_access_codes(&r.db).await.unwrap_or_default();
    let has_code = |id: &str| held.iter().any(|h| h == id);
    let mut wanted = BTreeMap::new();
    for a in &view.printers {
        if decided.get(&a.asset.id) != Some(&TowerState::Added) {
            continue;
        }
        match printer_from(a, &r.fields, &has_code) {
            Ok(config) => {
                let access_code = match config.connection {
                    Connection::Bambu { .. } => {
                        match r.secrets.access_code(&r.db, &a.asset.id).await {
                            Ok(c) => c,
                            Err(e) => {
                                tracing::error!("{}: its access code: {e}", config.name);
                                continue;
                            }
                        }
                    }
                    _ => None,
                };
                // A camera at an address may have a login POP keeps; without
                // it the camera is still tried, and says it refused.
                let camera_login = match &config.camera {
                    Some(pop_integrations::printers::Camera::Address { url }) => {
                        let login = r
                            .secrets
                            .camera_login(&r.db, &a.asset.id)
                            .await
                            .unwrap_or_else(|e| {
                                tracing::error!("{}: its camera's login: {e}", config.name);
                                None
                            });
                        if login
                            .as_ref()
                            .is_some_and(|l| l.origin != crate::cameras::origin(url))
                        {
                            tracing::warn!(
                                "{}: its camera's address changed in BAM!, so POP does not give it the login entered for the old one: enter it again on the desk",
                                config.name
                            );
                        }
                        login
                    }
                    _ => None,
                };
                // The printer's own login, only for the address it was
                // entered for: one changed in BAM! is not given it.
                let printer_login = match crate::printers::login_host(&config.connection) {
                    Some(url) => match r.secrets.printer_login(&r.db, &a.asset.id).await {
                        Ok(Some(l)) if l.origin == crate::cameras::origin(url) => Some(l.login),
                        Ok(Some(_)) => {
                            tracing::warn!(
                                "{}: its address changed in BAM!, so POP does not sign in to it with the login entered for the old one: enter it again on the desk",
                                config.name
                            );
                            None
                        }
                        Ok(None) => None,
                        Err(e) => {
                            tracing::error!("{}: its login: {e}", config.name);
                            None
                        }
                    },
                    None => None,
                };
                wanted.insert(
                    a.asset.id.clone(),
                    (config, access_code, camera_login, printer_login),
                );
            }
            Err(problems) => tracing::warn!(
                "{} is added to the tower but cannot run until it is right in BAM!: {}",
                a.asset.name,
                problems
                    .iter()
                    .map(|p| format!("{}: {}", p.field, p.problem))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
        }
    }
    running.retain(|id, _| {
        let keep = wanted.contains_key(id);
        if !keep {
            fleet.remove(id);
            r.senders.set(id, None);
        }
        keep
    });
    for (id, (config, access_code, camera_login, printer_login)) in wanted {
        let f = factory(
            &config.connection,
            access_code.as_deref(),
            printer_login.as_ref(),
            &r.pins,
        );
        let next = Running {
            config,
            access_code,
            camera_login,
            printer_login,
            watched: f.is_some(),
        };
        if running.get(&id) == Some(&next) {
            continue;
        }
        fleet.remove(&id);
        r.senders.set(&id, f.clone());
        if let Some(factory) = f {
            fleet.add(Printer {
                id: id.clone(),
                factory,
            });
        }
        running.insert(id, next);
    }
}

/// Tell the cameras' keeper the running printers' cameras, if they changed.
fn cameras(tx: &watch::Sender<crate::cameras::Wanted>, running: &BTreeMap<String, Running>) {
    let wanted: crate::cameras::Wanted = running
        .iter()
        .filter_map(|(id, r)| {
            crate::cameras::source_of(&r.config, r.access_code.as_deref(), r.camera_login.as_ref())
                .map(|source| {
                    (
                        id.clone(),
                        crate::cameras::Camera {
                            name: r.config.name.clone(),
                            source,
                        },
                    )
                })
        })
        .collect();
    tx.send_if_modified(|w| {
        let changed = *w != wanted;
        *w = wanted;
        changed
    });
}

/// Send every screen the tower's printers, if they changed.
/// Tell the beds what each printer reports, and say what is on each (#36).
/// A bed POP cannot read is said to have what it last had.
async fn beds(
    db: &SqlitePool,
    beds: &crate::bed::Beds,
    fleet: &Fleet,
    running: &BTreeMap<String, Running>,
    sent: &BTreeMap<String, (String, String)>,
) -> BTreeMap<String, crate::api::OnBed> {
    for id in running.keys() {
        if let Some(state) = fleet
            .state(id)
            .map(|s| crate::send::with_owner(s, sent.get(id)))
        {
            if let Err(e) = beds.observe(id, &state).await {
                tracing::error!("what is on {id}'s bed: {e}");
            }
            // A print POP sent, stopped for a hand (#88).
            if state.status == pop_printers::PrinterStatus::NeedsHand
                && let Some(j) = &state.job
                && let Err(e) = crate::send::needed_hand(db, id, &j.name).await
            {
                tracing::error!("{id} needing a hand: {e}");
            }
        }
    }
    beds.on_beds().await.unwrap_or_else(|e| {
        tracing::error!("what is on the beds: {e}");
        BTreeMap::new()
    })
}

/// What POP knows of each printer that its driver does not, by printer.
struct Known<'a> {
    /// What is on its bed (#36).
    on_beds: &'a BTreeMap<String, crate::api::OnBed>,
    /// The last print POP sent it, and whose (#45).
    sent: &'a BTreeMap<String, (String, String)>,
    /// Who waits for it (#46).
    lines: &'a BTreeMap<String, crate::api::Line>,
    /// Where it is on its print's drawing (#95).
    drawn: &'a BTreeMap<String, crate::api::DrawingNow>,
}

fn publish(
    events: &Events,
    tx: &watch::Sender<Vec<TowerPrinter>>,
    fleet: &Fleet,
    running: &BTreeMap<String, Running>,
    known: &Known<'_>,
    cameras: bool,
) {
    let Known {
        on_beds,
        sent,
        lines,
        drawn,
    } = known;
    let mut printers: Vec<TowerPrinter> = running
        .iter()
        .map(|(id, r)| TowerPrinter {
            id: id.clone(),
            name: r.config.name.clone(),
            state: crate::send::with_owner(
                fleet.state(id).unwrap_or_else(PrinterState::offline),
                sent.get(id),
            ),
            watched: r.watched,
            materials: r.config.materials.clone(),
            training: r.config.training.clone(),
            camera: cameras
                && crate::cameras::source_of(
                    &r.config,
                    r.access_code.as_deref(),
                    r.camera_login.as_ref(),
                )
                .is_some(),
            on_bed: on_beds.get(id).cloned(),
            line: lines.get(id).cloned(),
            drawing: drawn.get(id).copied(),
        })
        .collect();
    printers.sort_by_key(|a| a.name.to_lowercase());
    if *tx.borrow() == printers {
        return;
    }
    tx.send_replace(printers.clone());
    // After the receiver has them, so a snapshot taken at this event's id
    // includes them.
    events.publish(ServerEvent::Printers(printers));
}
