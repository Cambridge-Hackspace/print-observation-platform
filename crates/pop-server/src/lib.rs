//! POP's server (ADR 0001): the API, live updates over Server-Sent Events, and
//! the web app, from one binary.

pub mod access;
pub mod api;
pub mod assets;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod bed;
pub mod cameras;
pub mod card_sign_in;
pub mod checks;
pub mod config;
pub mod css_device;
pub mod db;
pub mod drawings;
pub mod events;
pub mod feedback;
pub mod filament;
pub mod guides;
pub mod health;
pub mod keys;
pub mod kiosks;
pub mod line;
pub mod messages;
pub mod models;
pub mod notices;
pub mod notify;
pub mod pins;
pub mod printers;
pub mod prints;
pub mod push;
pub mod report;
pub mod requests;
pub mod run;
pub mod secrets;
pub mod send;
pub mod settings;
pub mod sign_in;
pub mod sign_in_limit;
pub mod slicer_upload;
pub mod tell;
pub mod throne;
pub mod tower;
pub mod training;
pub mod updater;
pub mod users;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::Method,
    routing::{delete, get, post, put},
};
use sqlx::SqlitePool;
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::{
    access::{Class, Effect, Need, Reach, Route},
    api::Status,
    assets::Assets,
    events::Events,
    health::{Database, HealthCheck},
};

/// What every request handler can reach.
#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub events: Events,
    pub assets: Arc<dyn Assets>,
    /// What `/healthz` checks: the database, and each configured integration.
    pub checks: Arc<Vec<Arc<dyn HealthCheck>>>,
    /// Which requests are local (#7).
    pub access: config::Access,
    /// Where each enrolled kiosk last checked in from (#12): what makes a
    /// network the space's.
    pub kiosks: kiosks::Sightings,
    /// Where the printers come from (#20, #21), when BAM! is configured.
    pub bam: Option<Arc<printers::BamSource>>,
    /// Seals the secrets POP keeps for printers (#21).
    pub secrets: secrets::Secrets,
    /// The printer category as BAM! last said, kept in sync (#22).
    pub bam_view: Option<tokio::sync::watch::Receiver<pop_integrations::sync::View>>,
    /// How Throne's webhooks are checked (#83), when POP takes them.
    pub throne: Option<throne::Throne>,
    /// Where members' personal messages are handed (#70), when POP sends
    /// them: for telling a request's backers it came (#85).
    pub outbox: Option<messages::Messages>,
    /// The space's wishlist on Throne, where members chip in (#57).
    pub wishlist: Option<String>,
    /// The filament category as BAM! last said, kept in sync (#76), when
    /// `[filament]` is set.
    pub filament: Option<filament::FilamentSource>,
    /// The tower's printers, as every screen is sent them (#49).
    pub tower: tokio::sync::watch::Receiver<Vec<api::TowerPrinter>>,
    /// What the group chat was told about printers needing a hand (#55).
    pub told: tokio::sync::watch::Receiver<Vec<api::GroupNotice>>,
    /// Told when an admin decides about a printer, so the runner looks again.
    pub decided: Arc<tokio::sync::Notify>,
    /// The address phones reach POP at, if set (#49).
    pub public_url: Option<String>,
    /// Posts group notices (#68), once started.
    pub notifier: Option<notify::Notifier>,
    /// For POP's own requests out: Discord.
    pub http: reqwest::Client,
    /// Where stored files live: the data directory's files/ (#3, #71).
    pub files_dir: Option<std::path::PathBuf>,
    /// How published guides are offered to everyone (#94).
    pub guides: config::Guides,
    /// Each printer's camera and its health, when go2rtc is configured (#66).
    pub cameras: Option<tokio::sync::watch::Receiver<Vec<api::AdminCamera>>>,
    /// The go2rtc viewers watch through (#67).
    pub go2rtc: Option<pop_integrations::go2rtc::Go2rtc>,
    /// Places for viewers, across every camera.
    pub viewers: Arc<tokio::sync::Semaphore>,
    /// The cameras POP reads itself (#33).
    pub jpegs: cameras::Jpegs,
    /// What the public live stream carries (#134).
    pub public: config::Public,
    /// How kiosk sessions behave (#12).
    pub kiosk: config::Kiosk,
    /// How large, how many and how long prints wait (#40).
    pub prints: config::Prints,
    /// Feedback, filed as GitHub issues, when configured (#96).
    pub feedback: Option<Arc<feedback::Feedback>>,
    /// The providers members may sign in with, when any are configured (#14).
    pub sign_ins: Option<sign_in::SignIns>,
    /// Card taps at kiosks' readers, when card sign-in is configured (#19).
    pub card_sign_ins: Option<card_sign_in::CardSignIns>,
    /// Where training comes from (#17).
    pub training: config::Training,
    /// Whose relay sends members their messages (#70), by its name; or
    /// "email" when POP emails them itself.
    pub messages: Option<String>,
    /// POP's own email to members (#70), when it runs without CS:S.
    pub email: Option<messages::Mailer>,
    /// Alerts on members' phones (#70), where POP sends messages.
    pub push: Option<push::Pusher>,
    /// What is on each printer's bed (#36).
    pub beds: bed::Beds,
    /// How to send each running printer a print (#45), kept by the runner.
    pub senders: run::Senders,
    /// Told when a print is sent (#45), so the runner names its owner.
    pub sent: Arc<tokio::sync::Notify>,
    /// Who waits for which printer (#46).
    pub lines: line::Lines,
    /// Failed password sign-ins, recently, and how many are allowed (#135).
    pub sign_in_limit: sign_in_limit::SignInLimit,
}

impl AppState {
    pub fn new(db: SqlitePool, assets: Arc<dyn Assets>) -> Self {
        Self {
            beds: bed::Beds::new(db.clone()),
            senders: run::Senders::default(),
            sent: Arc::new(tokio::sync::Notify::new()),
            lines: line::Lines::new(db.clone()),
            sign_in_limit: sign_in_limit::SignInLimit::default(),
            checks: Arc::new(vec![Arc::new(Database(db.clone()))]),
            db,
            events: Events::new(),
            assets,
            access: config::Access::default(),
            bam: None,
            secrets: secrets::Secrets::none(),
            bam_view: None,
            filament: None,
            throne: None,
            outbox: None,
            wishlist: None,
            tower: tokio::sync::watch::channel(Vec::new()).1,
            told: tokio::sync::watch::channel(Vec::new()).1,
            decided: Arc::new(tokio::sync::Notify::new()),
            kiosks: kiosks::Sightings::default(),
            public_url: None,
            notifier: None,
            http: reqwest::Client::new(),
            files_dir: None,
            guides: config::Guides::default(),
            cameras: None,
            go2rtc: None,
            viewers: Arc::new(tokio::sync::Semaphore::new(cameras::MAX_VIEWERS)),
            jpegs: cameras::Jpegs::default(),
            public: config::Public::default(),
            kiosk: config::Kiosk::default(),
            prints: config::Prints::default(),
            feedback: None,
            sign_ins: None,
            card_sign_ins: None,
            training: config::Training::default(),
            messages: None,
            email: None,
            push: None,
        }
    }

    /// Show the cameras as this keeper keeps them (#66), and check go2rtc on
    /// /healthz.
    pub fn with_cameras(
        mut self,
        kept: cameras::Kept,
        go2rtc: pop_integrations::go2rtc::Go2rtc,
    ) -> Self {
        self.cameras = Some(kept.health);
        self.jpegs = kept.jpegs;
        self.go2rtc = Some(go2rtc.clone());
        self.with_check(cameras::Go2rtcHealth(go2rtc))
    }

    /// File feedback through this (#96).
    /// Sign in through these providers (#14).
    /// Where training comes from (#17). Without this, POP's desk.
    pub fn with_training(mut self, training: config::Training) -> Self {
        self.training = training;
        self
    }

    /// Say messages go through this provider's relay (#70).
    pub fn with_messages(mut self, provider: impl Into<String>) -> Self {
        self.messages = Some(provider.into());
        self
    }

    /// Say POP pushes alerts to members' phones (#70).
    pub fn with_push(mut self, p: push::Pusher) -> Self {
        self.push = Some(p);
        self
    }

    /// Say POP emails members their messages itself (#70).
    pub fn with_email(mut self, m: messages::Mailer) -> Self {
        self.messages = Some("email".to_owned());
        self.email = Some(m);
        self
    }

    /// Limit failed password sign-ins as `[sign_in]` says (#135).
    pub fn with_sign_in_limit(mut self, c: &config::SignIn) -> Self {
        self.sign_in_limit = sign_in_limit::SignInLimit::new(c);
        self
    }

    pub fn with_sign_ins(mut self, s: sign_in::SignIns) -> Self {
        self.sign_ins = Some(s);
        self
    }

    /// Sign members in by card at kiosks' readers (#19), and say on /healthz
    /// whether POP hears the broker.
    pub fn with_card_sign_ins(
        mut self,
        c: card_sign_in::CardSignIns,
        hearing: pop_integrations::css_device::Hearing,
    ) -> Self {
        self.card_sign_ins = Some(c);
        self.with_check(card_sign_in::BrokerHealth(hearing))
    }

    pub fn with_feedback(mut self, feedback: Arc<feedback::Feedback>) -> Self {
        self.feedback = Some(feedback);
        self
    }

    /// Carry the public live stream under these settings (#134).
    /// Kiosk sessions as configured (#12).
    pub fn with_kiosk(mut self, kiosk: config::Kiosk) -> Self {
        self.kiosk = kiosk;
        self
    }

    /// Keep prints within these limits (#40).
    pub fn with_prints(mut self, prints: config::Prints) -> Self {
        self.prints = prints;
        self
    }

    pub fn with_public(mut self, public: config::Public) -> Self {
        self.public = public;
        self
    }

    /// Offer published guides under these settings (#94).
    pub fn with_guides(mut self, guides: config::Guides) -> Self {
        self.guides = guides;
        self
    }

    /// Keep stored files (guide images) under `dir`.
    pub fn with_files_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.files_dir = Some(dir);
        self
    }

    /// Post group notices through this notifier (#68).
    pub fn with_notifier(mut self, notifier: notify::Notifier) -> Self {
        self.notifier = Some(notifier);
        self
    }

    /// The address phones reach POP at; empty for none.
    pub fn with_public_url(mut self, url: &str) -> Self {
        self.public_url = (!url.is_empty()).then(|| url.to_owned());
        self
    }

    /// Show the tower's printers as this runner runs them (#49).
    pub fn with_tower(
        mut self,
        tower: tokio::sync::watch::Receiver<Vec<api::TowerPrinter>>,
    ) -> Self {
        self.tower = tower;
        self
    }

    /// Show what the group chat was told, as these notices tell it (#55).
    pub fn with_told(mut self, told: tokio::sync::watch::Receiver<Vec<api::GroupNotice>>) -> Self {
        self.told = told;
        self
    }

    /// Follow BAM!'s printer category through this sync (#22), and check its
    /// live connection on /healthz.
    pub fn with_bam_sync(
        mut self,
        view: tokio::sync::watch::Receiver<pop_integrations::sync::View>,
    ) -> Self {
        self.bam_view = Some(view.clone());
        self.with_check(printers::BamLiveHealth(view))
    }

    /// Read the filament from this sync of BAM!'s filament category (#76),
    /// and check its live connection on /healthz.
    pub fn with_filament(mut self, source: filament::FilamentSource) -> Self {
        let check = filament::FilamentLiveHealth(source.view.clone());
        self.filament = Some(source);
        self.with_check(check)
    }

    /// Show members this wishlist to chip in on (#57).
    pub fn with_wishlist(mut self, url: &str) -> Self {
        self.wishlist = (!url.is_empty()).then(|| url.to_owned());
        self
    }

    /// Hand members' personal messages here (#70, #85).
    pub fn with_outbox(mut self, outbox: messages::Messages) -> Self {
        self.outbox = Some(outbox);
        self
    }

    /// Take Throne's webhooks, checked as this says (#83).
    pub fn with_throne(mut self, throne: throne::Throne) -> Self {
        self.throne = Some(throne);
        self
    }

    /// Read printers from this BAM!, and check it on /healthz.
    pub fn with_bam(mut self, source: printers::BamSource) -> Self {
        let source = Arc::new(source);
        self.bam = Some(source.clone());
        self.with_check(printers::BamHealth(source))
    }

    /// Seal secrets with this.
    pub fn with_secrets(mut self, secrets: secrets::Secrets) -> Self {
        self.secrets = secrets;
        self
    }

    /// Use these networks and proxies to tell local requests from remote ones.
    /// Without this, only this machine is local.
    pub fn with_access(mut self, access: config::Access) -> Self {
        self.access = access;
        self
    }

    /// Add a check to `/healthz`, for an integration that is configured.
    pub fn with_check(mut self, check: impl HealthCheck + 'static) -> Self {
        let mut checks = (*self.checks).clone();
        checks.push(Arc::new(check));
        self.checks = Arc::new(checks);
        self
    }

    /// The server's status, as `/api/status` and the live stream report it.
    pub async fn status(&self) -> Status {
        Status {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            // A database that cannot answer this is reported as schema 0
            // rather than taking the status down with it; /healthz is what
            // fails on a broken database.
            schema_version: db::schema_version(&self.db).await.unwrap_or(0),
            public_url: self.public_url.clone(),
        }
    }
}

/// Every route POP serves, with what it does and from where it may be
/// reached (#7). The web app's fallback, which serves files and changes
/// nothing, is outside the table.
pub fn routes() -> Vec<Route> {
    vec![
        Route {
            method: Method::GET,
            path: "/healthz",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(health::healthz),
        },
        Route {
            method: Method::GET,
            path: "/api/status",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(status),
        },
        Route {
            method: Method::GET,
            path: "/api/events",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(events::stream),
        },
        // ---- signing in and out (#11) ----
        Route {
            method: Method::POST,
            path: "/api/session",
            effect: Effect::Account,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: post(auth::sign_in),
        },
        Route {
            method: Method::DELETE,
            path: "/api/session",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(auth::sign_out),
        },
        Route {
            method: Method::GET,
            path: "/api/session",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(auth::session),
        },
        // ---- signing in through a provider (#14) ----
        // Anyone, from anywhere: they are how someone signs in. The callback
        // starts a session only for an ID token the provider signed.
        Route {
            method: Method::GET,
            path: "/api/sign-in/providers",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(sign_in::providers),
        },
        Route {
            method: Method::GET,
            path: "/api/sign-in/{id}",
            effect: Effect::Account,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(sign_in::start),
        },
        Route {
            method: Method::GET,
            path: "/api/sign-in/{id}/callback",
            effect: Effect::Account,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(sign_in::callback),
        },
        // ---- personal API keys (#13) ----
        // Each person's own: made, listed and revoked signed in, from
        // anywhere, as their other account settings are.
        Route {
            method: Method::GET,
            path: "/api/keys",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(keys::list),
        },
        Route {
            method: Method::POST,
            path: "/api/keys",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(keys::create),
        },
        Route {
            method: Method::DELETE,
            path: "/api/keys/{id}",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(keys::revoke),
        },
        // ---- prints waiting to be sent (#40) ----
        // Each member's own, from anywhere they are signed in; someone
        // else's is not found. Admins see and delete everyone's.
        Route {
            method: Method::GET,
            path: "/api/prints",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(prints::mine),
        },
        Route {
            method: Method::GET,
            path: "/api/prints/{id}",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(prints::one),
        },
        Route {
            method: Method::GET,
            path: "/api/prints/{id}/plates/{index}/thumbnail",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(prints::thumbnail),
        },
        // The browser's upload (#41): the file is the body, not JSON
        // (access::FILE_BODIES), bounded by [prints].max_file_mb as it
        // streams, as the slicer's is. The handler reads the body as a
        // stream, which axum's default limit does not reach.
        Route {
            method: Method::POST,
            path: "/api/prints",
            effect: Effect::Upload,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(prints::upload),
        },
        Route {
            method: Method::DELETE,
            path: "/api/prints/{id}",
            effect: Effect::Upload,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(prints::delete),
        },
        // ---- a member's personal messages by email (#70): their own ----
        Route {
            method: Method::GET,
            path: "/api/me/messages",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(messages::mine),
        },
        Route {
            method: Method::PUT,
            path: "/api/me/messages/email",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: put(messages::set_email),
        },
        Route {
            method: Method::DELETE,
            path: "/api/me/messages/email",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(messages::drop_email),
        },
        Route {
            method: Method::PUT,
            path: "/api/me/messages/kinds/{kind}",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: put(messages::want),
        },
        // ---- alerts on a member's phone (#70) ----
        Route {
            method: Method::GET,
            path: "/api/push/key",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(push::key),
        },
        Route {
            method: Method::POST,
            path: "/api/me/push",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(push::subscribe),
        },
        Route {
            method: Method::DELETE,
            path: "/api/me/push",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(push::unsubscribe),
        },
        // The emailed link's token, and the member signed in whose it is:
        // no public route changes anything but a sign-in.
        Route {
            method: Method::POST,
            path: "/api/messages/confirm",
            effect: Effect::Account,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(messages::confirm),
        },
        // "Tell me when it's done" (#62): the owner's own switch.
        Route {
            method: Method::PUT,
            path: "/api/prints/{id}/tell-me",
            effect: Effect::Upload,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: put(prints::tell_me),
        },
        // Which printers on the tower a print was sliced for (#24).
        Route {
            method: Method::GET,
            path: "/api/prints/{id}/printers",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(models::for_print),
        },
        // Settings (#89): the kiosk's, set on the desk over the file's, and
        // what each adapter is.
        Route {
            method: Method::GET,
            path: "/api/admin/settings",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(settings::list),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/settings/{key}",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(settings::set),
        },
        // Today's numbers (#88): an admin's.
        Route {
            method: Method::GET,
            path: "/api/admin/numbers",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(send::today),
        },
        // ---- the checks that can stop a print (#43) ----
        // How each behaves, tower-wide and for each printer: an admin's.
        Route {
            method: Method::GET,
            path: "/api/admin/checks",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(checks::list),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/checks/{check}",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(checks::set_tower),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/printers/{bam_id}/checks/{check}",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(checks::set_printer),
        },
        // Waiting in line for a busy printer (#46): a member's own place,
        // from the kiosk or a phone, as their own prints are.
        Route {
            method: Method::POST,
            path: "/api/printers/{bam_id}/line",
            effect: Effect::Upload,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(line::join),
        },
        Route {
            method: Method::DELETE,
            path: "/api/printers/{bam_id}/line",
            effect: Effect::Upload,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(line::leave),
        },
        // Sending a print (#45): at the kiosk, a member's own, to a free
        // printer on the tower, past the checks.
        Route {
            method: Method::POST,
            path: "/api/prints/{id}/send",
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Printer),
            reach: Reach::Anywhere,
            handler: post(send::send),
        },
        // "I've cleared the bed" (#47): at the kiosk, by a member, or an
        // admin where [kiosk] bed_cleared_by says.
        Route {
            method: Method::POST,
            path: "/api/printers/{bam_id}/bed-cleared",
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Printer),
            reach: Reach::Anywhere,
            handler: post(bed::cleared),
        },
        // Every check for sending a print to a printer (#44): its owner's,
        // from anywhere, to see before going to the tower.
        Route {
            method: Method::GET,
            path: "/api/prints/{id}/printers/{bam_id}/checks",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(checks::check),
        },
        // ---- printer models (#24) ----
        // What slicers call the printers, as admins join them to BAM!'s.
        Route {
            method: Method::GET,
            path: "/api/admin/models",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(models::list),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/model-aliases",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(models::add),
        },
        Route {
            method: Method::DELETE,
            path: "/api/admin/model-aliases/{id}",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: delete(models::remove),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/prints",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(prints::everyone),
        },
        // What a slicer asks first, with a key, to test the connection
        // (OctoPrint's; #37).
        Route {
            method: Method::GET,
            path: "/api/version",
            effect: Effect::Read,
            need: Need::Key,
            reach: Reach::Anywhere,
            handler: get(keys::version),
        },
        // The slicer's upload (#37): with a key, from anywhere, as a slicer
        // at home sends it. Its body is the print, so it is bounded by
        // [prints].max_file_mb as it streams, not by the default limit.
        Route {
            method: Method::POST,
            path: "/api/files/local",
            effect: Effect::Upload,
            need: Need::Key,
            reach: Reach::Anywhere,
            handler: post(slicer_upload::upload).layer(axum::extract::DefaultBodyLimit::disable()),
        },
        // What Cura's OctoPrint plugin reads besides (#37; slicer_upload):
        // its key check, and the printer and job it polls, read-only.
        Route {
            method: Method::GET,
            path: "/api/settings",
            effect: Effect::Read,
            need: Need::Key,
            reach: Reach::Anywhere,
            handler: get(slicer_upload::settings),
        },
        Route {
            method: Method::GET,
            path: "/api/printer",
            effect: Effect::Read,
            need: Need::Key,
            reach: Reach::Anywhere,
            handler: get(slicer_upload::printer),
        },
        Route {
            method: Method::GET,
            path: "/api/job",
            effect: Effect::Read,
            need: Need::Key,
            reach: Reach::Anywhere,
            handler: get(slicer_upload::job),
        },
        // And its select, after a queued upload: taken, and nothing done.
        Route {
            method: Method::POST,
            path: "/api/files/local/{id}",
            effect: Effect::Read,
            need: Need::Key,
            reach: Reach::Anywhere,
            handler: post(slicer_upload::select),
        },
        Route {
            method: Method::GET,
            path: "/api/me",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(auth::me),
        },
        // The signed-in member's prints running now (#51).
        Route {
            method: Method::GET,
            path: "/api/me/printing",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(send::mine),
        },
        // ---- managing accounts (#11) ----
        Route {
            method: Method::GET,
            path: "/api/admin/users",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(auth::list),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/users",
            effect: Effect::Account,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(auth::create),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/users/{id}/password",
            effect: Effect::Account,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(auth::reset_password),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/users/{id}/role",
            effect: Effect::Account,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(auth::set_role),
        },
        // ---- managing local users (#90) ----
        Route {
            method: Method::PUT,
            path: "/api/admin/users/{id}/name",
            effect: Effect::Account,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(auth::set_name),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/users/{id}/active",
            effect: Effect::Account,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(auth::set_active),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/users/{id}/training",
            effect: Effect::Account,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(auth::set_training),
        },
        // ---- printers from BAM! (#21) ----
        Route {
            method: Method::GET,
            path: "/api/admin/printers",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(printers::list),
        },
        // ---- feedback from any screen (#96) ----
        Route {
            method: Method::GET,
            path: "/api/feedback",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(feedback::settings),
        },
        Route {
            method: Method::POST,
            path: "/api/feedback",
            // A report: it reaches GitHub, never a printer. The role check,
            // feedback.file, is the handler's, from [feedback] roles.
            effect: Effect::Report,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(feedback::file).layer(axum::extract::DefaultBodyLimit::max(8 << 20)),
        },
        Route {
            method: Method::GET,
            path: "/api/feedback/{id}",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(feedback::status),
        },
        // ---- whether a member may use a printer, by their training (#17) ----
        // Their own answer, asked now: from anywhere, as /api/me is.
        Route {
            method: Method::GET,
            path: "/api/printers/{bam_id}/training",
            effect: Effect::Read,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: get(training::check),
        },
        // ---- "something looks wrong" (#63): told to the group, never the printer ----
        Route {
            method: Method::POST,
            path: "/api/printers/{bam_id}/report",
            effect: Effect::Report,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(report::report),
        },
        // ---- the filament in BAM! (#76): visibility-class, as the tower's
        // printers are: what is on the shelf is no secret at the space ----
        Route {
            method: Method::GET,
            path: "/api/filament",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            reach: Reach::Anywhere,
            handler: get(filament::list),
        },
        // ---- requesting a color (#81): seen as the shelf is; asked for and
        // backed by any member, from anywhere ----
        Route {
            method: Method::GET,
            path: "/api/requests",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            reach: Reach::Anywhere,
            handler: get(requests::get_all),
        },
        Route {
            method: Method::GET,
            path: "/api/wishlist",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            reach: Reach::Anywhere,
            handler: get(requests::wishlist),
        },
        Route {
            method: Method::POST,
            path: "/api/requests",
            effect: Effect::Content,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(requests::ask),
        },
        Route {
            method: Method::DELETE,
            path: "/api/requests/{id}",
            effect: Effect::Content,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(requests::withdraw),
        },
        Route {
            method: Method::POST,
            path: "/api/requests/{id}/support",
            effect: Effect::Content,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: post(requests::back),
        },
        Route {
            method: Method::DELETE,
            path: "/api/requests/{id}/support",
            effect: Effect::Content,
            need: Need::Account,
            reach: Reach::Anywhere,
            handler: delete(requests::unback),
        },
        // ---- Throne's webhooks (#83): signed with Throne's key, and nothing
        // else lets them in ----
        Route {
            method: Method::POST,
            path: "/api/throne/webhook",
            effect: Effect::Content,
            need: Need::Throne,
            reach: Reach::Anywhere,
            handler: post(throne::receive),
        },
        // ---- Throne's events that matched no request (#84): an admin's ----
        Route {
            method: Method::GET,
            path: "/api/admin/throne/unmatched",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(throne::unmatched),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/throne/unmatched/link",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(throne::link_unmatched),
        },
        // ---- from funded to on the shelf (#85): an admin's ----
        Route {
            method: Method::POST,
            path: "/api/admin/requests/{id}/ordered",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(requests::ordered),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/requests/{id}/received",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(requests::received),
        },
        // ---- adding a spool to BAM! (#259): an admin's ----
        Route {
            method: Method::POST,
            path: "/api/admin/filament/spools",
            effect: Effect::Stock,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(filament::add_spool),
        },
        // ---- linking a request to the Throne wishlist (#82): an admin's ----
        Route {
            method: Method::PUT,
            path: "/api/admin/requests/{id}/throne",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(requests::link),
        },
        // ---- weighing a spool back in (#79): printer-class, as a member's
        // hand at the space is ----
        Route {
            method: Method::POST,
            path: "/api/filament/{spool}/weigh",
            effect: Effect::Stock,
            need: Need::Class(Class::Printer),
            reach: Reach::Anywhere,
            handler: post(filament::weigh),
        },
        // ---- the spool on a printer (#78): visibility-class, as the
        // printer is; it names no one ----
        Route {
            method: Method::GET,
            path: "/api/printers/{bam_id}/spool",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            reach: Reach::Anywhere,
            handler: get(filament::on_printer),
        },
        // ---- the drawing of a print as it builds (#95): visibility-class,
        // as the tower's printers are ----
        Route {
            method: Method::GET,
            path: "/api/printers/{bam_id}/drawing",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            reach: Reach::Anywhere,
            handler: get(drawings::drawing),
        },
        // ---- watching a camera (#67, #58): visibility-class ----
        Route {
            method: Method::GET,
            path: "/api/printers/{bam_id}/camera/mse",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            // Visibility-class: anyone at the space, any member online (#12).
            reach: Reach::Anywhere,
            handler: get(cameras::watch_mse),
        },
        Route {
            method: Method::GET,
            path: "/api/printers/{bam_id}/camera/mjpeg",
            effect: Effect::Read,
            need: Need::Class(Class::Visibility),
            // Visibility-class: anyone at the space, any member online (#12).
            reach: Reach::Anywhere,
            handler: get(cameras::watch_mjpeg),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/cameras",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(cameras::list),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/printers/{bam_id}/add",
            // Which printers the tower runs: admin-class, from anywhere (#12).
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(printers::add),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/printers/{bam_id}/decline",
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(printers::decline),
        },
        // Published guides, for anyone, from anywhere (#94): read-only, like
        // every route a stranger can reach (ADR 0001).
        Route {
            method: Method::GET,
            path: "/api/public/guides",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(guides::public_list),
        },
        Route {
            method: Method::GET,
            path: "/api/public/guides/{slug}",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(guides::public_get),
        },
        Route {
            method: Method::GET,
            path: "/api/public/guides/{slug}/images/{id}",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(guides::public_image),
        },
        Route {
            method: Method::GET,
            path: "/api/public/error-guides",
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: get(guides::public_error_guides),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/error-guides",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(guides::admin_error_guides),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/error-guides/{key}",
            effect: Effect::Content,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(guides::admin_link_error_guide),
        },
        // Guides (#71): written by admins, from anywhere; nothing here
        // reaches a printer.
        Route {
            method: Method::GET,
            path: "/api/admin/guides",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(guides::admin_list),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/guides",
            effect: Effect::Content,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(guides::admin_create),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/guides/{slug}",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(guides::admin_get),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/guides/{slug}",
            effect: Effect::Content,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(guides::admin_update),
        },
        // Editing guides (#74): take one back to a draft.
        Route {
            method: Method::POST,
            path: "/api/admin/guides/{slug}/unpublish",
            effect: Effect::Content,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(guides::admin_unpublish),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/guides/{slug}/images",
            effect: Effect::Content,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(guides::admin_add_image),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/guides/{slug}/images/{id}",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(guides::admin_image),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/notify",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(notify::settings),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/notify/discord",
            // Where notices go, and a secret: admin-class, from anywhere (#12).
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(notify::set_webhook),
        },
        Route {
            method: Method::DELETE,
            path: "/api/admin/notify/discord",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: delete(notify::clear_webhook),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/notify/discord/test",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(notify::test_webhook),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/printers/{bam_id}/access-code",
            // A printer's settings: admin-class, from anywhere (#12).
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(printers::set_access_code),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/printers/{bam_id}/camera-login",
            // A printer's settings: admin-class, as its access code (#150).
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(printers::set_camera_login),
        },
        Route {
            method: Method::DELETE,
            path: "/api/admin/printers/{bam_id}/camera-login",
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: delete(printers::clear_camera_login),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/printers/{bam_id}/printer-login",
            // A printer's settings: admin-class, as its access code (#29, #30).
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(printers::set_printer_login),
        },
        Route {
            method: Method::DELETE,
            path: "/api/admin/printers/{bam_id}/printer-login",
            effect: Effect::ControlsPrinter,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: delete(printers::clear_printer_login),
        },
        // ---- automatic upgrades (#148) ----
        Route {
            method: Method::GET,
            path: "/api/updater/quiet",
            effect: Effect::Read,
            // For the updater, on this machine: it says which printers are
            // printing, and nothing more.
            need: Need::Anyone,
            reach: Reach::ThisMachine,
            handler: get(updater::quiet),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/updater",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(updater::status),
        },
        // ---- kiosks (#12): the print stations, and their word ----
        Route {
            method: Method::POST,
            path: "/api/kiosk/checkin",
            // Its credential is its need: a kiosk that is not enrolled is
            // refused by the handler, and what it vouches for is where the
            // request came from, never anything in it.
            effect: Effect::Read,
            need: Need::Anyone,
            reach: Reach::Anywhere,
            handler: post(kiosks::checkin),
        },
        // ---- a card tap at a kiosk's reader (#19) ----
        // Each needs the kiosk's own credential: a tap is for the kiosk whose
        // reader it was, and for nobody else.
        Route {
            method: Method::GET,
            path: "/api/kiosk/tap",
            effect: Effect::Read,
            need: Need::Kiosk,
            reach: Reach::Anywhere,
            handler: get(card_sign_in::waiting),
        },
        Route {
            method: Method::POST,
            path: "/api/kiosk/tap",
            effect: Effect::Account,
            need: Need::Kiosk,
            reach: Reach::Anywhere,
            handler: post(card_sign_in::take),
        },
        Route {
            method: Method::DELETE,
            path: "/api/kiosk/tap",
            effect: Effect::Account,
            need: Need::Kiosk,
            reach: Reach::Anywhere,
            handler: delete(card_sign_in::dismiss),
        },
        Route {
            method: Method::PUT,
            path: "/api/admin/kiosks/{id}/card-reader",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: put(kiosks::set_card_reader),
        },
        Route {
            method: Method::GET,
            path: "/api/admin/kiosks",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(kiosks::list),
        },
        Route {
            method: Method::POST,
            path: "/api/admin/kiosks",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: post(kiosks::enroll),
        },
        Route {
            method: Method::DELETE,
            path: "/api/admin/kiosks/{id}",
            effect: Effect::Settings,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: delete(kiosks::revoke),
        },
        // ---- the audit log (#8) ----
        Route {
            method: Method::GET,
            path: "/api/admin/audit",
            effect: Effect::Read,
            need: Need::Class(Class::Admin),
            reach: Reach::Anywhere,
            handler: get(auth::audit_log),
        },
    ]
}

/// Every route POP serves.
pub fn router(state: AppState) -> Router {
    router_with(routes(), state)
}

/// A router serving `table`, for a test that needs routes of its own.
pub fn router_with(table: Vec<Route>, state: AppState) -> Router {
    access::build(table, &state)
        .fallback(assets::spa)
        .with_state(state)
        // One structured log line per request, at the configured level.
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
}

async fn status(State(state): State<AppState>) -> Json<Status> {
    Json(state.status().await)
}
