//! Configuration: one TOML file, validated at startup (#2), with environment
//! overrides for secrets and container deployments.
//!
//! Every value has a default, so a missing file is a working configuration
//! for development; `pop.example.toml` documents each key with its default.
//! An override is `POP_<SECTION>_<KEY>`, upper-cased: `POP_SERVER_LISTEN`
//! overrides `server.listen`.
//!
//! Every error names what is wrong: the dotted key for a value in the file,
//! or the variable for an override, and what was expected.

use std::{
    fmt,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use ipnet::IpNet;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub server: Server,
    pub storage: Storage,
    pub log: Log,
    pub access: Access,
    pub bam: Bam,
    pub filament: Filament,
    pub go2rtc: Go2rtc,
    pub secrets: Secrets,
    pub guides: Guides,
    pub public: Public,
    pub kiosk: Kiosk,
    pub prints: Prints,
    pub feedback: Feedback,
    pub sign_in: SignIn,
    pub card_sign_in: CardSignIn,
    pub training: Training,
    pub messages: Messages,
    pub throne: Throne,
}

/// The space's Throne wishlist (#83): its webhooks tell POP what members
/// chip in for each request. Off until `webhook` is on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Throne {
    /// Take Throne's webhooks at /api/throne/webhook.
    pub webhook: bool,
    /// Throne's Ed25519 public key, as PEM or the base64 inside it. Empty:
    /// the key Throne publishes (crate::throne::THRONE_KEY).
    pub public_key: String,
    /// How far a webhook's timestamp may be from now, either way, in
    /// seconds: older is taken for a replay.
    pub tolerance_secs: u64,
    /// The space's wishlist on Throne, as members open it to chip in:
    /// `https://throne.com/...`. The tower shows it as a QR code (#57).
    /// Empty: none.
    pub wishlist_url: String,
}

impl Default for Throne {
    fn default() -> Self {
        Self {
            webhook: false,
            public_key: String::new(),
            tolerance_secs: 300,
            wishlist_url: String::new(),
        }
    }
}

/// Personal messages to a member about their own print (#70): through
/// CS:S's notification relay, or, without CS:S, by email from POP itself.
/// Never both. Off while neither is set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Messages {
    /// The `[[sign_in.providers]]` that is CS:S, by its id. POP hands it
    /// each message with its own client secret, and CS:S delivers it as the
    /// member chose there.
    pub provider: String,
    pub email: Email,
}

/// Email from POP to members who gave it their address and confirmed it
/// (#70). Off while `host` is empty.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Email {
    /// The SMTP server POP sends through.
    pub host: String,
    pub port: u16,
    pub security: EmailSecurity,
    /// POP's login on it, if it asks for one.
    pub username: String,
    /// A secret: give it as `POP_MESSAGES_EMAIL_PASSWORD`, not here.
    pub password: String,
    /// Who the messages are from: `POP <pop@example.org>`.
    pub from: String,
}

impl Default for Email {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 587,
            security: EmailSecurity::default(),
            username: String::new(),
            password: String::new(),
            from: String::new(),
        }
    }
}

impl fmt::Debug for Email {
    // Never the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Email")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("username", &self.username)
            .field(
                "password",
                &if self.password.is_empty() { "" } else { "****" },
            )
            .field("from", &self.from)
            .finish()
    }
}

/// How POP's connection to the SMTP server is kept private.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum EmailSecurity {
    /// Plain, then upgraded to TLS before anything is sent (port 587).
    #[default]
    Starttls,
    /// TLS from the start (port 465).
    Tls,
    /// None: only to a server on this machine.
    None,
}

/// Where training comes from (#17): which printers a member may use.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Training {
    pub source: TrainingSource,
    /// With `source = "css"`: the `[[sign_in.providers]]` that is CS:S, by
    /// its id. POP asks it with its own client secret.
    pub provider: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TrainingSource {
    /// Admins tick each account's training on POP's desk; a printer needs
    /// its BAM! training field's level.
    #[default]
    Local,
    /// CS:S says, asked at each use: a printer needs its BAM! CS:S tool.
    Css,
}

/// A card tap at a kiosk's reader signs the member in (#18): POP is a CS:S
/// device on the space's broker, and acts on the sealed leases CS:S's edge
/// sends it. docs/integrations/card-sign-in.md. Off while `broker` is empty;
/// on, it needs POP registered (`pop css-device register`) and a secrets key
/// to keep that identity sealed.
#[derive(Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct CardSignIn {
    /// The `[[sign_in.providers]]` whose accounts a member's taps sign in to,
    /// by its id: CS:S, whose `sub` is the member's id a lease carries.
    pub provider: String,
    /// The space's broker, where CS:S's edge leases its devices:
    /// `mqtt://host[:port]` or `mqtts://host[:port]`.
    pub broker: String,
    /// POP's login on the broker, if it asks for one.
    pub username: String,
    /// A secret: give it as `POP_CARD_SIGN_IN_PASSWORD`, not here.
    pub password: String,
}

impl fmt::Debug for CardSignIn {
    // Never the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CardSignIn")
            .field("provider", &self.provider)
            .field("broker", &self.broker)
            .field("username", &self.username)
            .field(
                "password",
                &if self.password.is_empty() { "" } else { "****" },
            )
            .finish()
    }
}

/// Signing in: how many failed password sign-ins are allowed (#135), and
/// the OpenID Connect providers (#14), CS:S first (#16), beside POP's own
/// passwords and cards. No providers configured: none offered.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SignIn {
    /// Failed sign-ins as one username, from anywhere, within the window,
    /// after which signing in as it is refused until the oldest ages out.
    pub failures_per_account: u32,
    /// The same for one client address (an IPv6 client's /64), whatever
    /// usernames it tries.
    pub failures_per_address: u32,
    /// The window failures are counted in, in seconds. 60 to 86400.
    pub failure_window_secs: u32,
    /// Each a `[[sign_in.providers]]` table.
    pub providers: Vec<Provider>,
}

impl Default for SignIn {
    fn default() -> Self {
        Self {
            failures_per_account: 10,
            failures_per_address: 50,
            failure_window_secs: 900,
            providers: Vec::new(),
        }
    }
}

/// One OpenID Connect provider members may sign in with.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    /// Its name in POP's addresses and records: lower-case letters, digits
    /// and dashes, as `css`. Changing it unlinks every account made with it.
    pub id: String,
    /// What the button says: "Sign in with {label}".
    pub label: String,
    /// The provider's issuer URL; its discovery document is at
    /// `{issuer}/.well-known/openid-configuration`. https, or http on this
    /// machine.
    pub issuer: String,
    pub client_id: String,
    /// The client's secret, when the provider gave one. A secret: give it as
    /// `POP_SIGN_IN_<ID>_CLIENT_SECRET` (the id upper-cased, dashes as
    /// underscores), not here.
    #[serde(default)]
    pub client_secret: String,
    /// Scopes asked for beside `openid`.
    #[serde(default = "default_scopes")]
    pub scopes: Vec<String>,
    /// The ID token claim that lists the member's roles or groups.
    #[serde(default = "default_roles_claim")]
    pub roles_claim: String,
    /// Holding any of these roles makes a member a POP admin at sign-in,
    /// and losing all of them takes back what that gave (cal, 2026-11-19).
    /// Empty: POP's desk alone decides who is an admin.
    #[serde(default)]
    pub admin_roles: Vec<String>,
}

fn default_scopes() -> Vec<String> {
    vec!["profile".into()]
}

fn default_roles_claim() -> String {
    "roles".into()
}

impl fmt::Debug for Provider {
    // Never the client secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Provider")
            .field("id", &self.id)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &if self.client_secret.is_empty() {
                    ""
                } else {
                    "****"
                },
            )
            .finish_non_exhaustive()
    }
}

impl Provider {
    /// The environment variable its client secret is given in.
    pub fn secret_var(&self) -> String {
        format!(
            "POP_SIGN_IN_{}_CLIENT_SECRET",
            self.id.to_ascii_uppercase().replace('-', "_")
        )
    }
}

/// Feedback from any screen, filed as GitHub issues (#96) by a GitHub App
/// installed on the repository. Off while `app_id` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Feedback {
    /// The GitHub App's id. Empty: no feedback button anywhere.
    pub app_id: String,
    /// Its installation on the repository.
    pub installation_id: String,
    /// The App's private key (PEM), as a file only POP can read. A secret.
    pub private_key_file: String,
    /// Where issues go: "owner/name".
    pub repo: String,
    /// GitHub's API.
    pub api: String,
    /// The branch screenshots go on.
    pub branch: String,
    /// The roles that hold `feedback.file`: "admin", "member".
    pub roles: Vec<String>,
    /// How many reports one person may file in an hour.
    pub per_hour: u32,
}

impl Default for Feedback {
    fn default() -> Self {
        Self {
            app_id: String::new(),
            installation_id: String::new(),
            private_key_file: String::new(),
            repo: "Cambridge-Hackspace/print-observation-platform".into(),
            api: "https://api.github.com".into(),
            branch: "feedback-attachments".into(),
            roles: vec!["admin".into()],
            per_hour: 10,
        }
    }
}

/// What the public live stream (`/api/events`) carries to anyone who is
/// neither signed in nor at the space (#134).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Public {
    /// Whether owners' first names go out on it. Off: nobody is named, in a
    /// printer's job or a notice. Signed-in screens and the space's own
    /// network always see names.
    pub owner_names: bool,
}

/// Sessions at the kiosk (#12).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Kiosk {
    /// How long a session started at a kiosk lasts with the screen left
    /// alone, in seconds: the countdown the screen shows. 15 to 3600.
    pub idle_secs: u32,
    /// Who may say a printer's bed is cleared at the kiosk (#47).
    pub bed_cleared_by: BedClearedBy,
    /// How long a free printer is held for the first in its line (#46), in
    /// seconds. 60 to 3600.
    pub turn_hold_secs: u32,
}

/// Who may say a bed is cleared (#47).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BedClearedBy {
    /// Any member signed in at the kiosk.
    Member,
    /// Only an admin.
    Admin,
}

impl Default for Kiosk {
    fn default() -> Self {
        Self {
            idle_secs: 90,
            bed_cleared_by: BedClearedBy::Member,
            turn_hold_secs: 300,
        }
    }
}

/// Prints waiting to be sent (#40): how large, how many, and for how long.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Prints {
    /// The largest one file may be, in megabytes. 1 to 4000.
    pub max_file_mb: u64,
    /// All of one member's waiting prints together, in megabytes. At least
    /// `max_file_mb`.
    pub member_mb: u64,
    /// How many prints one member may have waiting. 1 to 1000.
    pub max_waiting: u32,
    /// How many days a print waits unsent before it is deleted and its owner
    /// told. 1 to 365.
    pub keep_days: u32,
}

impl Default for Prints {
    fn default() -> Self {
        Self {
            max_file_mb: 200,
            member_mb: 1000,
            max_waiting: 20,
            keep_days: 14,
        }
    }
}

impl Prints {
    pub fn max_file_bytes(&self) -> u64 {
        self.max_file_mb * 1024 * 1024
    }
    pub fn member_bytes(&self) -> u64 {
        self.member_mb * 1024 * 1024
    }
    pub fn keep_secs(&self) -> i64 {
        i64::from(self.keep_days) * 86_400
    }
}

/// The go2rtc that serves the printers' cameras (#66), as its own service.
/// Off while `url` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Go2rtc {
    /// go2rtc's API address: http://127.0.0.1:1984. Empty: no cameras.
    pub url: String,
    /// go2rtc's `api.username`. Empty: go2rtc asks for none.
    pub username: String,
    /// go2rtc's `api.password`. A secret: give it as POP_GO2RTC_PASSWORD.
    pub password: String,
}

/// Where POP reads its printers (#20, #21). Off while `url` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Bam {
    /// BAM!'s address: https://bam.example.org. Empty: no BAM!.
    pub url: String,
    /// POP's API token. A secret: give it as POP_BAM_TOKEN rather than here.
    pub token: String,
    /// The id of the BAM! category whose assets are the printers.
    pub category: String,
    /// Which of the category's fields give each printer's settings.
    pub fields: pop_integrations::printers::FieldMap,
}

/// Where POP reads the filament (#76): a BAM! category weighed in grams,
/// each spool an asset whose stock is its grams, read through `[bam]`'s
/// address and token. POP keeps no stock of its own. Off while `category`
/// is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Filament {
    /// The id of the BAM! category the spools are in, directly or in its
    /// subcategories (one per material, say).
    pub category: String,
    /// Which of its fields give each spool's material, color and so on.
    pub fields: FilamentFields,
    /// Whether an admin may add a spool to BAM! from POP (#259). Set it
    /// once POP's BAM! token has `assets.write` in the filament's scope:
    /// POP cannot ask BAM! what its token may do.
    pub add_spools: bool,
}

/// Which BAM! field, by key, gives each of a spool's details.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FilamentFields {
    /// "PLA", "PETG": what a slicer's file names its material as.
    pub material: String,
    pub color: String,
    pub brand: String,
    /// "space" for bought by the space, "communal" for bought together
    /// (#80).
    pub bought: String,
    /// Its color as `#RRGGBB`, for drawing it (#77). Optional: a spool
    /// without one is drawn plain.
    pub swatch: String,
    /// What the spool weighs empty, in grams (#79), so a spool weighed back
    /// in on its reel is taken as its filament. Optional.
    pub tare: String,
}

impl Default for FilamentFields {
    fn default() -> Self {
        Self {
            material: "material".into(),
            color: "color".into(),
            brand: "brand".into(),
            bought: "bought".into(),
            swatch: "swatch".into(),
            tare: "tare".into(),
        }
    }
}

/// How published guides are offered to everyone (#94).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Guides {
    /// The license each published guide is shown under: "CC BY-SA 4.0".
    /// Empty: none is shown.
    pub license: String,
    /// Whether search engines may index the public guides. Off: every
    /// public guide answer says noindex.
    pub indexable: bool,
}

/// Where secrets POP keeps (a Bambu printer's access code) are sealed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Secrets {
    /// 32 random bytes in base64 (`openssl rand -base64 32`). A secret: give
    /// it as POP_SECRETS_KEY. Empty: POP refuses to keep secrets.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Server {
    /// The address and port the server listens on.
    pub listen: SocketAddr,
    /// The address phones reach POP at: https://pop.example.org. The tower
    /// shows it as a QR code (#49). Empty: no QR code.
    pub public_url: String,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 8080)),
            public_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Storage {
    /// Where the database and the stored print files live.
    pub data_dir: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("data"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// Lines for a person reading a terminal.
    #[default]
    Text,
    /// One JSON object per line, for a log collector.
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Log {
    pub level: LogLevel,
    pub format: LogFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Access {
    /// The space's own networks. A request from one of these is local while
    /// an enrolled kiosk has checked in from that same network lately (#12,
    /// crate::access). Empty means nothing is local.
    pub local_networks: Vec<IpNet>,
    /// Reverse proxies whose forwarding headers are believed. A request that
    /// carries `Forwarded` or `X-Forwarded-For` from any other peer is remote,
    /// whatever its address: a proxy on this machine would otherwise make every
    /// request it passes on look local.
    pub trusted_proxies: Vec<IpNet>,
}

impl Config {
    /// The sign-in providers' settings, each named by its place in the list.
    /// A card sign-in needs a broker that parses, and a provider that exists
    /// and can keep a secret: CS:S gives card sign-ins only to an app that
    /// has one.
    fn validate_training(&self) -> Result<(), ConfigError> {
        let t = &self.training;
        if t.source == TrainingSource::Local {
            return Ok(());
        }
        let Some(p) = self.sign_in.providers.iter().find(|p| p.id == t.provider) else {
            return Err(err(
                "training.provider",
                format!(
                    "{:?}: expected the id of one of the [[sign_in.providers]], as \"css\", with training from CS:S",
                    t.provider
                ),
            ));
        };
        if p.client_secret.is_empty() {
            return Err(err(
                p.secret_var(),
                format!(
                    "is not set, with training from {}: POP asks it with its own client secret",
                    p.label
                ),
            ));
        }
        Ok(())
    }

    fn validate_messages(&self) -> Result<(), ConfigError> {
        let m = &self.messages;
        let e = &m.email;
        if !e.host.is_empty() {
            if !m.provider.is_empty() {
                return Err(err(
                    "messages.email.host",
                    "is set beside messages.provider: with CS:S, CS:S delivers members' messages and POP keeps no address, so leave one of them empty".to_owned(),
                ));
            }
            if e.from.parse::<lettre::message::Mailbox>().is_err() {
                return Err(err(
                    "messages.email.from",
                    format!(
                        "{:?}: expected who POP's email is from, as \"POP <pop@example.org>\"",
                        e.from
                    ),
                ));
            }
            if e.security == EmailSecurity::None
                && !matches!(e.host.as_str(), "localhost" | "127.0.0.1" | "::1")
            {
                return Err(err(
                    "messages.email.security",
                    format!(
                        "\"none\" sends members' addresses and messages unencrypted: only to a server on this machine, not {:?}",
                        e.host
                    ),
                ));
            }
            if self.server.public_url.is_empty() {
                return Err(err(
                    "server.public_url",
                    "is not set, with email to members: each member confirms their address by a link to POP".to_owned(),
                ));
            }
        }
        if m.provider.is_empty() {
            return Ok(());
        }
        let Some(p) = self.sign_in.providers.iter().find(|p| p.id == m.provider) else {
            return Err(err(
                "messages.provider",
                format!(
                    "{:?}: expected the id of one of the [[sign_in.providers]], as \"css\", whose relay sends members their messages",
                    m.provider
                ),
            ));
        };
        if p.client_secret.is_empty() {
            return Err(err(
                p.secret_var(),
                format!(
                    "is not set, with messages through {}: POP hands them over with its own client secret",
                    p.label
                ),
            ));
        }
        Ok(())
    }

    fn validate_card_sign_in(&self) -> Result<(), ConfigError> {
        let c = &self.card_sign_in;
        if c.broker.is_empty() {
            return Ok(());
        }
        pop_integrations::css_device::Broker::parse(&c.broker, &c.username, &c.password)
            .map_err(|e| err("card_sign_in.broker", e))?;
        let Some(p) = self.sign_in.providers.iter().find(|p| p.id == c.provider) else {
            return Err(err(
                "card_sign_in.provider",
                format!(
                    "{:?}: expected the id of one of the [[sign_in.providers]], as \"css\"",
                    c.provider
                ),
            ));
        };
        if self.secrets.key.is_empty() {
            return Err(err(
                "secrets.key",
                format!(
                    "is not set, with card sign-in through {}: POP keeps its CS:S device identity sealed with it",
                    p.label
                ),
            ));
        }
        Ok(())
    }

    fn validate_sign_in(&self) -> Result<(), ConfigError> {
        let mut seen = Vec::new();
        for (i, p) in self.sign_in.providers.iter().enumerate() {
            let at = |k: &str| format!("sign_in.providers[{i}].{k}");
            if p.id.is_empty()
                || p.id.len() > 32
                || !p
                    .id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return Err(err(
                    at("id"),
                    format!("{:?}: lower-case letters, digits and dashes, 1 to 32", p.id),
                ));
            }
            if seen.contains(&p.id) {
                return Err(err(at("id"), format!("{:?} is used twice", p.id)));
            }
            seen.push(p.id.clone());
            if p.label.trim().is_empty() {
                return Err(err(
                    at("label"),
                    "is empty: what the sign-in button names, as \"CS:S\"",
                ));
            }
            if !secure_or_here(&p.issuer) {
                return Err(err(
                    at("issuer"),
                    format!(
                        "{:?}: expected the provider's https:// address (http only on this machine)",
                        p.issuer
                    ),
                ));
            }
            if p.client_id.is_empty() {
                return Err(err(
                    at("client_id"),
                    "is empty: the client id the provider gave POP",
                ));
            }
            if p.roles_claim.is_empty() {
                return Err(err(
                    at("roles_claim"),
                    "is empty: the claim that lists roles, as \"roles\"",
                ));
            }
        }
        self.validate_card_sign_in()?;
        self.validate_training()?;
        self.validate_messages()?;
        if !self.sign_in.providers.is_empty() && self.server.public_url.is_empty() {
            return Err(err(
                "server.public_url",
                "is empty, with a sign-in provider: the provider sends members back to POP at it",
            ));
        }
        Ok(())
    }
}

/// An https:// address, or an http:// one on this machine.
fn secure_or_here(u: &str) -> bool {
    if let Some(rest) = u.strip_prefix("https://") {
        return !rest.is_empty();
    }
    u.strip_prefix("http://").is_some_and(|rest| {
        if rest.starts_with('[') {
            // An IPv6 literal: this machine's only.
            return rest.starts_with("[::1]")
                && matches!(rest.as_bytes().get(5), None | Some(b'/' | b':'));
        }
        let host = rest.split(['/', ':']).next().unwrap_or("");
        matches!(host, "localhost" | "127.0.0.1")
    })
}

/// What is wrong, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// The dotted key in the file (`server.listen`), the environment variable
    /// (`POP_SERVER_LISTEN`), or the file itself when it cannot be read.
    pub key: String,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.key, self.message)
    }
}

impl std::error::Error for ConfigError {}

fn err(key: impl Into<String>, message: impl Into<String>) -> ConfigError {
    ConfigError {
        key: key.into(),
        message: message.into(),
    }
}

/// The file read when none is named, if it exists.
pub const DEFAULT_PATH: &str = "pop.toml";

impl Config {
    /// Parse and validate a configuration file's text. `origin` names it in
    /// errors about the file as a whole.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let de = toml::Deserializer::new(text);
        let config: Config = serde_path_to_error::deserialize(de).map_err(|e| {
            let key = e.path().to_string();
            let inner = e.into_inner();
            // toml's message carries the line and a caret; the first line
            // after its header is the part worth showing.
            let message = inner.message().trim().to_owned();
            if key == "." || key.is_empty() {
                err("the configuration", message)
            } else {
                err(key, message)
            }
        })?;
        config.validate()?;
        Ok(config)
    }

    /// Read the configuration: the file at `path` if one is named (it must
    /// exist), else `pop.toml` if it exists, else the defaults; then the
    /// environment's overrides, read through `env`.
    pub fn load(
        path: Option<&Path>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let mut config = match path {
            Some(p) => Self::parse(&read(p)?)?,
            None if Path::new(DEFAULT_PATH).exists() => {
                Self::parse(&read(Path::new(DEFAULT_PATH))?)?
            }
            None => Self::default(),
        };
        config.apply_env(env)?;
        config.validate()?;
        config.validate_whole()?;
        Ok(config)
    }

    fn apply_env(&mut self, env: impl Fn(&str) -> Option<String>) -> Result<(), ConfigError> {
        if let Some(v) = env("POP_SERVER_LISTEN") {
            self.server.listen = v.parse().map_err(|e| {
                err(
                    "POP_SERVER_LISTEN",
                    format!("{e}: expected an address and port, such as 127.0.0.1:8080, not {v:?}"),
                )
            })?;
        }
        if let Some(v) = env("POP_STORAGE_DATA_DIR") {
            self.storage.data_dir = PathBuf::from(v);
            if self.storage.data_dir.as_os_str().is_empty() {
                return Err(err(
                    "POP_STORAGE_DATA_DIR",
                    "is empty: unset it for the configured directory, or name one",
                ));
            }
        }
        if let Some(v) = env("POP_LOG_LEVEL") {
            self.log.level = enum_value("POP_LOG_LEVEL", &v)?;
        }
        if let Some(v) = env("POP_LOG_FORMAT") {
            self.log.format = enum_value("POP_LOG_FORMAT", &v)?;
        }
        if let Some(v) = env("POP_ACCESS_LOCAL_NETWORKS") {
            self.access.local_networks = networks("POP_ACCESS_LOCAL_NETWORKS", &v)?;
        }
        if let Some(v) = env("POP_ACCESS_TRUSTED_PROXIES") {
            self.access.trusted_proxies = networks("POP_ACCESS_TRUSTED_PROXIES", &v)?;
        }
        let set = |var: &str, slot: &mut String| {
            if let Some(v) = env(var) {
                *slot = v;
            }
        };
        set("POP_SERVER_PUBLIC_URL", &mut self.server.public_url);
        set("POP_BAM_URL", &mut self.bam.url);
        set("POP_BAM_TOKEN", &mut self.bam.token);
        set("POP_BAM_CATEGORY", &mut self.bam.category);
        let f = &mut self.bam.fields;
        set("POP_BAM_FIELDS_CONNECTION", &mut f.connection);
        set("POP_BAM_FIELDS_ADDRESS", &mut f.address);
        set("POP_BAM_FIELDS_CAMERA", &mut f.camera);
        set("POP_BAM_FIELDS_MODEL", &mut f.model);
        set("POP_BAM_FIELDS_MATERIALS", &mut f.materials);
        set("POP_BAM_FIELDS_TRAINING", &mut f.training);
        set("POP_BAM_FIELDS_SERIAL", &mut f.serial);
        set("POP_BAM_FIELDS_CSS_TOOL", &mut f.css_tool);
        set("POP_FILAMENT_CATEGORY", &mut self.filament.category);
        let f = &mut self.filament.fields;
        set("POP_FILAMENT_FIELDS_MATERIAL", &mut f.material);
        set("POP_FILAMENT_FIELDS_COLOR", &mut f.color);
        set("POP_FILAMENT_FIELDS_BRAND", &mut f.brand);
        set("POP_FILAMENT_FIELDS_BOUGHT", &mut f.bought);
        set("POP_FILAMENT_FIELDS_SWATCH", &mut f.swatch);
        set("POP_FILAMENT_FIELDS_TARE", &mut f.tare);
        if let Some(v) = env("POP_TRAINING_SOURCE") {
            self.training.source = enum_value("POP_TRAINING_SOURCE", &v)?;
        }
        set("POP_TRAINING_PROVIDER", &mut self.training.provider);
        set("POP_MESSAGES_PROVIDER", &mut self.messages.provider);
        set("POP_MESSAGES_EMAIL_HOST", &mut self.messages.email.host);
        set(
            "POP_MESSAGES_EMAIL_USERNAME",
            &mut self.messages.email.username,
        );
        set(
            "POP_MESSAGES_EMAIL_PASSWORD",
            &mut self.messages.email.password,
        );
        set("POP_MESSAGES_EMAIL_FROM", &mut self.messages.email.from);
        set("POP_FEEDBACK_APP_ID", &mut self.feedback.app_id);
        for p in &mut self.sign_in.providers {
            let var = p.secret_var();
            set(&var, &mut p.client_secret);
        }
        set("POP_CARD_SIGN_IN_PROVIDER", &mut self.card_sign_in.provider);
        set("POP_CARD_SIGN_IN_BROKER", &mut self.card_sign_in.broker);
        set("POP_CARD_SIGN_IN_USERNAME", &mut self.card_sign_in.username);
        set("POP_CARD_SIGN_IN_PASSWORD", &mut self.card_sign_in.password);
        set(
            "POP_FEEDBACK_INSTALLATION_ID",
            &mut self.feedback.installation_id,
        );
        set(
            "POP_FEEDBACK_PRIVATE_KEY_FILE",
            &mut self.feedback.private_key_file,
        );
        set("POP_FEEDBACK_REPO", &mut self.feedback.repo);
        set("POP_FEEDBACK_API", &mut self.feedback.api);
        set("POP_GO2RTC_URL", &mut self.go2rtc.url);
        set("POP_GO2RTC_USERNAME", &mut self.go2rtc.username);
        set("POP_GO2RTC_PASSWORD", &mut self.go2rtc.password);
        set("POP_SECRETS_KEY", &mut self.secrets.key);
        set("POP_GUIDES_LICENSE", &mut self.guides.license);
        if let Some(v) = env("POP_THRONE_WEBHOOK") {
            self.throne.webhook = match v.as_str() {
                "true" => true,
                "false" => false,
                _ => {
                    return Err(err(
                        "POP_THRONE_WEBHOOK",
                        format!("{v:?}: expected true or false"),
                    ));
                }
            };
        }
        set("POP_THRONE_PUBLIC_KEY", &mut self.throne.public_key);
        set("POP_THRONE_WISHLIST_URL", &mut self.throne.wishlist_url);
        if let Some(v) = env("POP_PUBLIC_OWNER_NAMES") {
            self.public.owner_names = match v.as_str() {
                "true" => true,
                "false" => false,
                _ => {
                    return Err(err(
                        "POP_PUBLIC_OWNER_NAMES",
                        format!("{v:?}: expected true or false"),
                    ));
                }
            };
        }
        if let Some(v) = env("POP_KIOSK_IDLE_SECS") {
            self.kiosk.idle_secs = v.parse().map_err(|_| {
                err(
                    "POP_KIOSK_IDLE_SECS",
                    format!("{v:?}: expected a number of seconds"),
                )
            })?;
        }
        if let Some(v) = env("POP_KIOSK_TURN_HOLD_SECS") {
            self.kiosk.turn_hold_secs = v.parse().map_err(|_| {
                err(
                    "POP_KIOSK_TURN_HOLD_SECS",
                    format!("{v:?}: expected a number of seconds"),
                )
            })?;
        }
        if let Some(v) = env("POP_KIOSK_BED_CLEARED_BY") {
            self.kiosk.bed_cleared_by = match v.as_str() {
                "member" => BedClearedBy::Member,
                "admin" => BedClearedBy::Admin,
                _ => {
                    return Err(err(
                        "POP_KIOSK_BED_CLEARED_BY",
                        format!("{v:?}: expected member or admin"),
                    ));
                }
            };
        }
        if let Some(v) = env("POP_GUIDES_INDEXABLE") {
            self.guides.indexable = match v.as_str() {
                "true" => true,
                "false" => false,
                _ => {
                    return Err(err(
                        "POP_GUIDES_INDEXABLE",
                        format!("{v:?}: expected true or false"),
                    ));
                }
            };
        }
        // Each override that has a form is checked here, so its error names
        // the variable rather than the file's key.
        if env("POP_SERVER_PUBLIC_URL").is_some()
            && !self.server.public_url.is_empty()
            && !is_http(&self.server.public_url)
        {
            return Err(err(
                "POP_SERVER_PUBLIC_URL",
                format!(
                    "{:?}: expected the http:// or https:// address phones reach POP at",
                    self.server.public_url
                ),
            ));
        }
        if env("POP_BAM_URL").is_some() && !self.bam.url.is_empty() && !is_http(&self.bam.url) {
            return Err(err(
                "POP_BAM_URL",
                format!(
                    "{:?}: expected an http:// or https:// address",
                    self.bam.url
                ),
            ));
        }
        if env("POP_GO2RTC_URL").is_some()
            && !self.go2rtc.url.is_empty()
            && !is_http(&self.go2rtc.url)
        {
            return Err(err(
                "POP_GO2RTC_URL",
                format!(
                    "{:?}: expected go2rtc's http:// or https:// API address",
                    self.go2rtc.url
                ),
            ));
        }
        if env("POP_SECRETS_KEY").is_some()
            && !self.secrets.key.is_empty()
            && !is_key(&self.secrets.key)
        {
            return Err(err(
                "POP_SECRETS_KEY",
                "must be 32 bytes in base64, as `openssl rand -base64 32` makes",
            ));
        }
        Ok(())
    }

    /// Checks across keys, once the environment's overrides are in: a file
    /// may leave a secret to the environment.
    fn validate_whole(&self) -> Result<(), ConfigError> {
        let w = &self.throne.wishlist_url;
        if !w.is_empty() && !(w.starts_with("https://") && w.len() > "https://".len()) {
            return Err(err(
                "throne.wishlist_url",
                "is the wishlist's address, as https://...",
            ));
        }
        if self.throne.webhook {
            if let Err(e) = crate::throne::key_from(&self.throne.public_key) {
                return Err(err("throne.public_key", e));
            }
            if !(1..=3600).contains(&self.throne.tolerance_secs) {
                return Err(err("throne.tolerance_secs", "is from 1 to 3600 seconds"));
            }
        }
        self.validate_sign_in()?;
        let u = &self.server.public_url;
        if !u.is_empty() && !is_http(u) {
            return Err(err(
                "server.public_url",
                format!("{u:?}: expected the http:// or https:// address phones reach POP at"),
            ));
        }
        let b = &self.bam;
        if !b.url.is_empty() {
            if !is_http(&b.url) {
                return Err(err(
                    "bam.url",
                    format!("{:?}: expected an http:// or https:// address", b.url),
                ));
            }
            if b.token.is_empty() {
                return Err(err(
                    "bam.token",
                    "is empty, with bam.url set: give POP's BAM! token as POP_BAM_TOKEN",
                ));
            }
            if b.category.is_empty() {
                return Err(err(
                    "bam.category",
                    "is empty, with bam.url set: name the printer category's id",
                ));
            }
        }
        let f = &b.fields;
        for (key, v) in [
            ("bam.fields.connection", &f.connection),
            ("bam.fields.address", &f.address),
            ("bam.fields.camera", &f.camera),
            ("bam.fields.model", &f.model),
            ("bam.fields.materials", &f.materials),
            ("bam.fields.training", &f.training),
            ("bam.fields.serial", &f.serial),
            ("bam.fields.css_tool", &f.css_tool),
        ] {
            if v.is_empty() {
                return Err(err(
                    key,
                    "is empty: name the BAM! field's key, or leave it out for the default",
                ));
            }
        }
        if !self.filament.category.is_empty() && b.url.is_empty() {
            return Err(err(
                "filament.category",
                "is set, but bam.url is empty: the filament is read from BAM!",
            ));
        }
        let f = &self.filament.fields;
        for (key, v) in [
            ("filament.fields.material", &f.material),
            ("filament.fields.color", &f.color),
            ("filament.fields.brand", &f.brand),
            ("filament.fields.bought", &f.bought),
            ("filament.fields.swatch", &f.swatch),
            ("filament.fields.tare", &f.tare),
        ] {
            if v.is_empty() {
                return Err(err(
                    key,
                    "is empty: name the BAM! field's key, or leave it out for the default",
                ));
            }
        }
        let f = &self.feedback;
        if !f.app_id.is_empty() {
            for (key, v) in [
                ("feedback.installation_id", &f.installation_id),
                ("feedback.private_key_file", &f.private_key_file),
            ] {
                if v.is_empty() {
                    return Err(err(key, "is empty, with feedback.app_id set"));
                }
            }
            if f.repo.split('/').filter(|p| !p.is_empty()).count() != 2 {
                return Err(err(
                    "feedback.repo",
                    format!("{:?}: expected owner/name", f.repo),
                ));
            }
            if !is_http(&f.api) {
                return Err(err(
                    "feedback.api",
                    format!("{:?}: expected an http(s) address", f.api),
                ));
            }
        }
        if let Some(r) = f
            .roles
            .iter()
            .find(|r| !["admin", "member"].contains(&r.as_str()))
        {
            return Err(err(
                "feedback.roles",
                format!("{r:?} is not a role: use \"admin\" or \"member\""),
            ));
        }
        if f.per_hour == 0 {
            return Err(err("feedback.per_hour", "must be at least 1"));
        }
        let g = &self.go2rtc;
        if !g.url.is_empty() && !is_http(&g.url) {
            return Err(err(
                "go2rtc.url",
                format!(
                    "{:?}: expected go2rtc's http:// or https:// API address",
                    g.url
                ),
            ));
        }
        if g.username.is_empty() != g.password.is_empty() {
            return Err(err(
                if g.username.is_empty() {
                    "go2rtc.username"
                } else {
                    "go2rtc.password"
                },
                "go2rtc's user name and password go together: give both (the password as POP_GO2RTC_PASSWORD), or neither",
            ));
        }
        if !self.secrets.key.is_empty() && !is_key(&self.secrets.key) {
            return Err(err(
                "secrets.key",
                "must be 32 bytes in base64, as `openssl rand -base64 32` makes",
            ));
        }
        Ok(())
    }

    /// Checks no type can express.
    fn validate(&self) -> Result<(), ConfigError> {
        let s = &self.sign_in;
        if s.failures_per_account == 0 {
            return Err(err("sign_in.failures_per_account", "must be at least 1"));
        }
        if s.failures_per_address == 0 {
            return Err(err("sign_in.failures_per_address", "must be at least 1"));
        }
        if !(60..=86400).contains(&s.failure_window_secs) {
            return Err(err(
                "sign_in.failure_window_secs",
                format!(
                    "{}: failures are counted over 60 to 86400 seconds",
                    s.failure_window_secs
                ),
            ));
        }
        if !(60..=3600).contains(&self.kiosk.turn_hold_secs) {
            return Err(err(
                "kiosk.turn_hold_secs",
                format!(
                    "{}: a printer is held for its line 60 to 3600 seconds",
                    self.kiosk.turn_hold_secs
                ),
            ));
        }
        if !(15..=3600).contains(&self.kiosk.idle_secs) {
            return Err(err(
                "kiosk.idle_secs",
                format!(
                    "{}: a kiosk session lasts 15 to 3600 seconds left alone",
                    self.kiosk.idle_secs
                ),
            ));
        }
        let p = &self.prints;
        if !(1..=4000).contains(&p.max_file_mb) {
            return Err(err(
                "prints.max_file_mb",
                format!("{}: a file may be 1 to 4000 MB", p.max_file_mb),
            ));
        }
        if p.member_mb < p.max_file_mb || p.member_mb > 1_000_000 {
            return Err(err(
                "prints.member_mb",
                format!(
                    "{}: a member's prints together are at least prints.max_file_mb ({}), \
                     so one largest file fits, and at most 1000000 MB",
                    p.member_mb, p.max_file_mb
                ),
            ));
        }
        if !(1..=1000).contains(&p.max_waiting) {
            return Err(err(
                "prints.max_waiting",
                format!(
                    "{}: a member may have 1 to 1000 prints waiting",
                    p.max_waiting
                ),
            ));
        }
        if !(1..=365).contains(&p.keep_days) {
            return Err(err(
                "prints.keep_days",
                format!("{}: a print waits 1 to 365 days", p.keep_days),
            ));
        }
        if self.storage.data_dir.as_os_str().is_empty() {
            return Err(err(
                "storage.data_dir",
                "is empty: name a directory, or leave the key out for ./data",
            ));
        }
        Ok(())
    }

    pub fn database_path(&self) -> PathBuf {
        self.storage.data_dir.join("pop.db")
    }
}

fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// 32 bytes in base64.
fn is_key(k: &str) -> bool {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(k)
        .is_ok_and(|k| k.len() == 32)
}

/// A comma-separated list of networks from an environment variable.
fn networks(var: &str, v: &str) -> Result<Vec<IpNet>, ConfigError> {
    v.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse().map_err(|_| {
                err(
                    var,
                    format!("{s:?} is not a network: expected CIDR notation, such as 192.168.1.0/24, comma-separated"),
                )
            })
        })
        .collect()
}

fn read(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path)
        .map_err(|e| err(path.display().to_string(), format!("cannot be read: {e}")))
}

/// An enum's value from an environment variable, through the same names the
/// file uses, so the two cannot disagree.
fn enum_value<T: for<'de> Deserialize<'de>>(var: &str, v: &str) -> Result<T, ConfigError> {
    T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(v))
        .map_err(|e| err(var, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issuer_is_https_or_on_this_machine() {
        for ok in [
            "https://css.example.org",
            "https://css.example.org/realms/space",
            "http://localhost:8080",
            "http://127.0.0.1",
            "http://[::1]:3000/x",
            "http://[::1]",
        ] {
            assert!(secure_or_here(ok), "{ok}");
        }
        for bad in [
            "",
            "https://",
            "http://css.example.org",
            "http://[2001:db8::1]",
            "http://[::10]",
            "http://localhost.evil.example",
            "http://127.0.0.1.evil.example",
            "ftp://localhost",
        ] {
            assert!(!secure_or_here(bad), "{bad}");
        }
    }

    #[test]
    fn training_from_cs_s_needs_a_provider_with_a_secret() {
        let base = "[server]\npublic_url = \"https://pop.example.org\"\n[[sign_in.providers]]\nid = \"css\"\nlabel = \"CS:S\"\nissuer = \"https://css.example.org\"\nclient_id = \"pop\"\nclient_secret = \"s\"\n[training]\nsource = \"css\"\nprovider = \"css\"\n";
        let c: Config = toml::from_str(base).unwrap();
        assert_eq!(c.training.source, TrainingSource::Css);
        assert_eq!(c.validate_sign_in(), Ok(()));
        // The desk's training, the default, needs nothing.
        let local: Config =
            toml::from_str(&base.replace("source = \"css\"\nprovider = \"css\"\n", "")).unwrap();
        assert_eq!(local.training.source, TrainingSource::Local);
        assert_eq!(local.validate_sign_in(), Ok(()));
        for (edit, key) in [
            (
                base.replace("provider = \"css\"\n", "provider = \"bam\"\n"),
                "training.provider",
            ),
            (
                base.replace("client_secret = \"s\"\n", ""),
                "POP_SIGN_IN_CSS_CLIENT_SECRET",
            ),
        ] {
            let c: Config = toml::from_str(&edit).unwrap();
            assert_eq!(
                c.validate_sign_in().map_err(|e| e.key),
                Err(key.to_owned()),
                "{edit}"
            );
        }
        assert!(
            toml::from_str::<Config>(&base.replace("\"css\"\nprovider", "\"saml\"\nprovider"))
                .is_err()
        );
    }

    #[test]
    fn email_to_members_needs_a_sender_privacy_and_a_link_and_never_beside_the_relay() {
        let base = "[server]\npublic_url = \"https://pop.example.org\"\n[messages.email]\nhost = \"smtp.example.org\"\nusername = \"pop\"\nfrom = \"POP <pop@example.org>\"\n";
        let c: Config = toml::from_str(base).unwrap();
        assert_eq!(c.validate_sign_in(), Ok(()));
        assert_eq!(
            (c.messages.email.port, c.messages.email.security),
            (587, EmailSecurity::Starttls)
        );
        let relay = "[[sign_in.providers]]\nid = \"css\"\nlabel = \"CS:S\"\nissuer = \"https://css.example.org\"\nclient_id = \"pop\"\nclient_secret = \"s\"\n[messages]\nprovider = \"css\"\n";
        for (edit, key) in [
            (format!("{relay}{base}"), "messages.email.host"),
            (
                base.replace("POP <pop@example.org>", "pop"),
                "messages.email.from",
            ),
            (
                format!("{base}security = \"none\"\n"),
                "messages.email.security",
            ),
            (
                base.replace(
                    "public_url = \"https://pop.example.org\"",
                    "public_url = \"\"",
                ),
                "server.public_url",
            ),
        ] {
            let c: Config = toml::from_str(&edit).unwrap_or_else(|e| panic!("{edit}: {e}"));
            assert_eq!(
                c.validate_sign_in().map_err(|e| e.key),
                Err(key.to_owned()),
                "{edit}"
            );
        }
        // Unencrypted only to this machine.
        let local: Config = toml::from_str(
            &format!("{base}security = \"none\"\n").replace("smtp.example.org", "localhost"),
        )
        .unwrap();
        assert_eq!(local.validate_sign_in(), Ok(()));
        // The password never shows.
        let mut secret = c.messages.email.clone();
        secret.password = "hunter2".into();
        assert!(!format!("{secret:?}").contains("hunter2"));
    }

    #[test]
    fn messages_through_a_relay_need_a_provider_with_a_secret() {
        let base = "[server]\npublic_url = \"https://pop.example.org\"\n[[sign_in.providers]]\nid = \"css\"\nlabel = \"CS:S\"\nissuer = \"https://css.example.org\"\nclient_id = \"pop\"\nclient_secret = \"s\"\n[messages]\nprovider = \"css\"\n";
        let c: Config = toml::from_str(base).unwrap();
        assert_eq!(c.messages.provider, "css");
        assert_eq!(c.validate_sign_in(), Ok(()));
        // Off, the default, needs nothing.
        let off: Config =
            toml::from_str(&base.replace("[messages]\nprovider = \"css\"\n", "")).unwrap();
        assert_eq!(off.messages, Messages::default());
        assert_eq!(off.validate_sign_in(), Ok(()));
        for (edit, key) in [
            (
                base.replace("provider = \"css\"\n", "provider = \"bam\"\n"),
                "messages.provider",
            ),
            (
                base.replace("client_secret = \"s\"\n", ""),
                "POP_SIGN_IN_CSS_CLIENT_SECRET",
            ),
        ] {
            let c: Config = toml::from_str(&edit).unwrap();
            assert_eq!(
                c.validate_sign_in().map_err(|e| e.key),
                Err(key.to_owned()),
                "{edit}"
            );
        }
    }

    #[test]
    fn a_card_sign_in_needs_a_broker_a_provider_and_a_secrets_key() {
        let base = "[server]\npublic_url = \"https://pop.example.org\"\n[[sign_in.providers]]\nid = \"css\"\nlabel = \"CS:S\"\nissuer = \"https://css.example.org\"\nclient_id = \"pop\"\nclient_secret = \"s\"\n[secrets]\nkey = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n[card_sign_in]\nprovider = \"css\"\nbroker = \"mqtt://192.168.1.20\"\n";
        let c: Config = toml::from_str(base).unwrap();
        assert_eq!(c.validate_sign_in(), Ok(()));
        // Off unless a broker is named, whatever else is set.
        let off: Config =
            toml::from_str(&base.replace("broker = \"mqtt://192.168.1.20\"\n", "")).unwrap();
        assert_eq!(off.validate_sign_in(), Ok(()));
        for (edit, key) in [
            (
                base.replace("mqtt://192.168.1.20", "tcp://192.168.1.20"),
                "card_sign_in.broker",
            ),
            (
                base.replace("provider = \"css\"", "provider = \"bam\""),
                "card_sign_in.provider",
            ),
            (
                base.replace(
                    "key = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n",
                    "",
                ),
                "secrets.key",
            ),
        ] {
            let c: Config = toml::from_str(&edit).unwrap();
            assert_eq!(
                c.validate_sign_in().map_err(|e| e.key),
                Err(key.to_owned()),
                "{edit}"
            );
        }
        // The password is never shown.
        let c: Config = toml::from_str(&format!("{base}password = \"hunter2\"\n")).unwrap();
        assert!(!format!("{c:?}").contains("hunter2"));
    }

    #[test]
    fn a_provider_is_checked_and_needs_the_public_address() {
        let base = "[server]\npublic_url = \"https://pop.example.org\"\n[[sign_in.providers]]\nid = \"css\"\nlabel = \"CS:S\"\nissuer = \"https://css.example.org\"\nclient_id = \"pop\"\n";
        let c: Config = toml::from_str(base).unwrap();
        assert_eq!(c.validate_sign_in(), Ok(()));
        assert_eq!(c.sign_in.providers[0].scopes, ["profile"]);
        assert_eq!(c.sign_in.providers[0].roles_claim, "roles");
        assert_eq!(
            c.sign_in.providers[0].secret_var(),
            "POP_SIGN_IN_CSS_CLIENT_SECRET"
        );
        for (edit, key) in [
            (
                base.replace("id = \"css\"", "id = \"CS S\""),
                "sign_in.providers[0].id",
            ),
            (
                base.replace("https://css", "http://css"),
                "sign_in.providers[0].issuer",
            ),
            (
                base.replace("client_id = \"pop\"", "client_id = \"\""),
                "sign_in.providers[0].client_id",
            ),
            (
                base.replace("label = \"CS:S\"", "label = \" \""),
                "sign_in.providers[0].label",
            ),
            (
                base.replace("public_url = \"https://pop.example.org\"", ""),
                "server.public_url",
            ),
            (
                format!(
                    "{base}[[sign_in.providers]]\nid = \"css\"\nlabel = \"x\"\nissuer = \"https://b.example\"\nclient_id = \"y\"\n"
                ),
                "sign_in.providers[1].id",
            ),
        ] {
            let c: Config = toml::from_str(&edit).unwrap();
            assert_eq!(c.validate_sign_in().unwrap_err().key, key, "{edit}");
        }
        // The secret never shows in a log.
        let mut p = c.sign_in.providers[0].clone();
        p.client_secret = "s3cret".into();
        assert!(!format!("{p:?}").contains("s3cret"));
    }

    #[test]
    fn failed_sign_ins_are_limited_by_default_and_the_limits_are_checked() {
        let d = Config::default().sign_in;
        assert_eq!(
            (
                d.failures_per_account,
                d.failures_per_address,
                d.failure_window_secs
            ),
            (10, 50, 900)
        );
        let c = Config::parse(
            "[sign_in]\nfailures_per_account = 3\nfailures_per_address = 7\nfailure_window_secs = 60\n",
        )
        .unwrap();
        assert_eq!(
            (
                c.sign_in.failures_per_account,
                c.sign_in.failures_per_address,
                c.sign_in.failure_window_secs
            ),
            (3, 7, 60)
        );
        for (text, key) in [
            ("failures_per_account = 0", "sign_in.failures_per_account"),
            ("failures_per_address = 0", "sign_in.failures_per_address"),
            ("failure_window_secs = 59", "sign_in.failure_window_secs"),
            ("failure_window_secs = 86401", "sign_in.failure_window_secs"),
        ] {
            assert_eq!(
                parse_err(&format!("[sign_in]\n{text}\n")).key,
                key,
                "{text}"
            );
        }
        for text in ["failure_window_secs = 60", "failure_window_secs = 86400"] {
            assert!(
                Config::parse(&format!("[sign_in]\n{text}\n")).is_ok(),
                "{text}"
            );
        }
    }

    fn parse_err(text: &str) -> ConfigError {
        Config::parse(text).expect_err(text)
    }

    fn env_err(vars: &[(&str, &str)]) -> ConfigError {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        Config::load(None, |k| {
            vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
        })
        .expect_err("an error")
    }

    // ---- every kind of invalid value names its key ----------------------------

    #[test]
    fn an_unknown_key_is_named() {
        let e = parse_err("[server]\nlisten = \"127.0.0.1:8080\"\nlsiten = \"x\"\n");
        assert_eq!(e.key, "server.lsiten");
        assert!(
            e.message.contains("listen"),
            "the message offers the right key: {e}"
        );
    }

    #[test]
    fn an_unknown_section_is_named() {
        let e = parse_err("[serverr]\nlisten = \"127.0.0.1:8080\"\n");
        assert_eq!(e.key, "serverr");
        assert!(
            e.message.contains("`server`"),
            "the message offers the right section: {e}"
        );
    }

    #[test]
    fn a_wrong_type_names_the_key_and_what_was_expected() {
        let e = parse_err("[server]\nlisten = 8080\n");
        assert_eq!(e.key, "server.listen");
        assert!(e.message.contains("expected"), "{e}");
    }

    #[test]
    fn a_listen_address_without_a_port_names_the_key() {
        let e = parse_err("[server]\nlisten = \"0.0.0.0\"\n");
        assert_eq!(e.key, "server.listen");
    }

    #[test]
    fn prints_limits_have_defaults_and_bounds() {
        let p = Config::default().prints;
        assert_eq!(
            (p.max_file_mb, p.member_mb, p.max_waiting, p.keep_days),
            (200, 1000, 20, 14)
        );
        let c = Config::parse(
            "[prints]\nmax_file_mb = 50\nmember_mb = 50\nmax_waiting = 3\nkeep_days = 2\n",
        )
        .unwrap();
        assert_eq!(c.prints.max_file_bytes(), 50 << 20);
        assert_eq!(c.prints.keep_secs(), 2 * 86_400);
        for (toml, key) in [
            ("max_file_mb = 0", "prints.max_file_mb"),
            ("max_file_mb = 4001\nmember_mb = 5000", "prints.max_file_mb"),
            ("member_mb = 199", "prints.member_mb"),
            ("max_waiting = 0", "prints.max_waiting"),
            ("max_waiting = 1001", "prints.max_waiting"),
            ("keep_days = 0", "prints.keep_days"),
            ("keep_days = 366", "prints.keep_days"),
        ] {
            assert_eq!(parse_err(&format!("[prints]\n{toml}\n")).key, key, "{toml}");
        }
        for ok in [
            "max_file_mb = 4000\nmember_mb = 4000",
            "member_mb = 200",
            "max_waiting = 1000",
            "keep_days = 365",
        ] {
            assert!(Config::parse(&format!("[prints]\n{ok}\n")).is_ok(), "{ok}");
        }
    }

    #[test]
    fn an_empty_data_dir_names_the_key() {
        let e = parse_err("[storage]\ndata_dir = \"\"\n");
        assert_eq!(e.key, "storage.data_dir");
    }

    #[test]
    fn an_unknown_log_level_names_the_key_and_the_choices() {
        let e = parse_err("[log]\nlevel = \"loud\"\n");
        assert_eq!(e.key, "log.level");
        assert!(e.message.contains("debug"), "{e}");
    }

    #[test]
    fn an_unknown_log_format_names_the_key() {
        let e = parse_err("[log]\nformat = \"xml\"\n");
        assert_eq!(e.key, "log.format");
    }

    #[test]
    fn a_network_that_is_not_cidr_names_the_key_and_its_place() {
        let e = parse_err("[access]\nlocal_networks = [\"10.0.0.0/8\", \"the-shop\"]\n");
        assert_eq!(e.key, "access.local_networks[1]");
    }

    #[test]
    fn text_that_is_not_toml_is_refused() {
        let e = parse_err("[server\n");
        assert_eq!(e.key, "the configuration");
    }

    #[test]
    fn a_named_file_that_is_missing_is_named() {
        let e = Config::load(Some(Path::new("/no/such/pop.toml")), |_| None).unwrap_err();
        assert_eq!(e.key, "/no/such/pop.toml");
    }

    #[test]
    fn a_bad_override_names_its_variable() {
        for (var, value) in [
            ("POP_SERVER_LISTEN", "0.0.0.0"),
            ("POP_STORAGE_DATA_DIR", ""),
            ("POP_LOG_LEVEL", "loud"),
            ("POP_LOG_FORMAT", "xml"),
            ("POP_ACCESS_LOCAL_NETWORKS", "10.0.0.0/8, the-shop"),
            ("POP_ACCESS_TRUSTED_PROXIES", "a-proxy"),
            ("POP_SECRETS_KEY", "c2hvcnQ="),
            ("POP_BAM_URL", "bam.example.org"),
            ("POP_GO2RTC_URL", "127.0.0.1:1984"),
        ] {
            assert_eq!(env_err(&[(var, value)]).key, var, "{var}={value:?}");
        }
    }

    // ---- what valid configuration means -----------------------------------------

    #[test]
    fn an_empty_file_is_the_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn values_in_the_file_are_used() {
        let c = Config::parse(
            "[server]\nlisten = \"0.0.0.0:9000\"\n[storage]\ndata_dir = \"/var/lib/pop\"\n\
             [log]\nlevel = \"debug\"\nformat = \"json\"\n[access]\nlocal_networks = [\"192.168.1.0/24\", \"fd00::/8\"]\n",
        )
        .unwrap();
        assert_eq!(c.server.listen, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(c.database_path(), PathBuf::from("/var/lib/pop/pop.db"));
        assert_eq!(c.log.level, LogLevel::Debug);
        assert_eq!(c.log.format, LogFormat::Json);
        assert_eq!(c.access.local_networks.len(), 2);
    }

    #[test]
    fn an_override_beats_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pop.toml");
        std::fs::write(
            &path,
            "[server]\nlisten = \"127.0.0.1:1\"\n[log]\nlevel = \"warn\"\n",
        )
        .unwrap();
        let c = Config::load(Some(&path), |k| match k {
            "POP_SERVER_LISTEN" => Some("0.0.0.0:2".into()),
            "POP_ACCESS_LOCAL_NETWORKS" => Some("10.0.0.0/8,192.168.0.0/16".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(c.server.listen, "0.0.0.0:2".parse().unwrap());
        assert_eq!(
            c.log.level,
            LogLevel::Warn,
            "a key with no override keeps the file's value"
        );
        assert_eq!(c.access.local_networks.len(), 2);
    }

    #[test]
    fn the_sample_documents_exactly_the_defaults() {
        let sample = include_str!("../../../pop.example.toml");
        assert_eq!(Config::parse(sample).unwrap(), Config::default());
    }

    #[test]
    fn bam_needs_its_token_and_category_once_it_has_an_address() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let e = Config::load(None, env(&[("POP_BAM_URL", "https://bam.example.org")])).unwrap_err();
        assert_eq!(e.key, "bam.token");
        let e = Config::load(
            None,
            env(&[
                ("POP_BAM_URL", "https://bam.example.org"),
                ("POP_BAM_TOKEN", "bam_x"),
            ]),
        )
        .unwrap_err();
        assert_eq!(e.key, "bam.category");
        let e = Config::load(None, env(&[("POP_BAM_URL", "bam.example.org")])).unwrap_err();
        assert_eq!(
            e.key, "POP_BAM_URL",
            "an override's error names its variable"
        );
        let e = Config::parse("[bam]\nurl = \"bam.example.org\"\n")
            .and_then(|c| c.validate_whole().map(|()| c))
            .unwrap_err();
        assert_eq!(e.key, "bam.url", "and the file's names its key");
        let c = Config::load(
            None,
            env(&[
                ("POP_BAM_URL", "https://bam.example.org"),
                ("POP_BAM_TOKEN", "bam_x"),
                ("POP_BAM_CATEGORY", "c1"),
            ]),
        )
        .unwrap();
        assert_eq!(c.bam.token, "bam_x");
    }

    #[test]
    fn filament_is_read_from_bam_and_needs_it() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let e = Config::load(None, env(&[("POP_FILAMENT_CATEGORY", "f1")])).unwrap_err();
        assert_eq!(e.key, "filament.category");
        let c = Config::load(
            None,
            env(&[
                ("POP_BAM_URL", "https://bam.example.org"),
                ("POP_BAM_TOKEN", "bam_x"),
                ("POP_BAM_CATEGORY", "c1"),
                ("POP_FILAMENT_CATEGORY", "f1"),
                ("POP_FILAMENT_FIELDS_MATERIAL", "mat"),
                ("POP_FILAMENT_FIELDS_COLOR", "col"),
                ("POP_FILAMENT_FIELDS_BRAND", "make"),
                ("POP_FILAMENT_FIELDS_BOUGHT", "paid"),
                ("POP_FILAMENT_FIELDS_SWATCH", "hex"),
                ("POP_FILAMENT_FIELDS_TARE", "empty"),
            ]),
        )
        .unwrap();
        assert_eq!(c.filament.category, "f1");
        assert_eq!(
            c.filament.fields,
            FilamentFields {
                material: "mat".into(),
                color: "col".into(),
                brand: "make".into(),
                bought: "paid".into(),
                swatch: "hex".into(),
                tare: "empty".into(),
            }
        );
        for field in ["material", "color", "brand", "bought", "swatch", "tare"] {
            let e = Config::parse(&format!("[filament.fields]\n{field} = \"\"\n"))
                .and_then(|c| c.validate_whole().map(|()| c))
                .unwrap_err();
            assert_eq!(e.key, format!("filament.fields.{field}"));
        }
    }

    #[test]
    fn go2rtc_needs_an_address_and_its_user_name_and_password_together() {
        let whole = |toml: &str| Config::parse(toml).and_then(|c| c.validate_whole().map(|()| c));
        let e = whole("[go2rtc]\nurl = \"127.0.0.1:1984\"\n").unwrap_err();
        assert_eq!(e.key, "go2rtc.url");
        let e =
            whole("[go2rtc]\nurl = \"http://127.0.0.1:1984\"\nusername = \"pop\"\n").unwrap_err();
        assert_eq!(e.key, "go2rtc.password", "a user name with no password");
        let e = whole("[go2rtc]\nurl = \"http://127.0.0.1:1984\"\npassword = \"p\"\n").unwrap_err();
        assert_eq!(e.key, "go2rtc.username", "a password with no user name");
        let c = whole("[go2rtc]\nurl = \"http://127.0.0.1:1984\"\n").unwrap();
        assert_eq!(c.go2rtc.url, "http://127.0.0.1:1984", "neither is fine");
        // The password from the environment, as the sample says to give it.
        let c = Config::load(None, |k| match k {
            "POP_GO2RTC_URL" => Some("http://127.0.0.1:1984".to_owned()),
            "POP_GO2RTC_USERNAME" => Some("pop".to_owned()),
            "POP_GO2RTC_PASSWORD" => Some("from-env".to_owned()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            (c.go2rtc.username.as_str(), c.go2rtc.password.as_str()),
            ("pop", "from-env")
        );
    }

    #[test]
    fn the_public_address_must_be_one_and_its_error_names_where_it_came_from() {
        let e = env_err(&[("POP_SERVER_PUBLIC_URL", "pop.example.org")]);
        assert_eq!(e.key, "POP_SERVER_PUBLIC_URL");
        let e = Config::parse("[server]\npublic_url = \"pop.example.org\"\n")
            .and_then(|c| c.validate_whole().map(|()| c))
            .unwrap_err();
        assert_eq!(e.key, "server.public_url");
        let c = Config::parse("[server]\npublic_url = \"https://pop.example.org\"\n").unwrap();
        assert_eq!(c.server.public_url, "https://pop.example.org");
        let c = Config::load(None, |k| {
            (k == "POP_SERVER_PUBLIC_URL").then(|| "http://10.0.0.5:8080".to_owned())
        })
        .unwrap();
        assert_eq!(c.server.public_url, "http://10.0.0.5:8080");
    }

    #[test]
    fn feedback_is_off_unless_its_app_is_named_and_then_needs_the_rest() {
        let whole = |toml: &str| Config::parse(toml).and_then(|c| c.validate_whole().map(|()| c));
        let c = whole("").unwrap();
        assert!(c.feedback.app_id.is_empty(), "off by default");
        assert_eq!(c.feedback.roles, ["admin"], "admins only by default");
        let e = whole("[feedback]\napp_id = \"1\"\n").unwrap_err();
        assert_eq!(e.key, "feedback.installation_id");
        let e = whole("[feedback]\napp_id = \"1\"\ninstallation_id = \"2\"\n").unwrap_err();
        assert_eq!(e.key, "feedback.private_key_file");
        let e = whole(
            "[feedback]\napp_id = \"1\"\ninstallation_id = \"2\"\nprivate_key_file = \"k\"\nrepo = \"pop\"\n",
        )
        .unwrap_err();
        assert_eq!(e.key, "feedback.repo");
        let e = whole("[feedback]\nroles = [\"admin\", \"everyone\"]\n").unwrap_err();
        assert_eq!(e.key, "feedback.roles");
        let e = whole("[feedback]\nper_hour = 0\n").unwrap_err();
        assert_eq!(e.key, "feedback.per_hour");
        let c = whole(
            "[feedback]\napp_id = \"1\"\ninstallation_id = \"2\"\nprivate_key_file = \"k\"\nroles = [\"admin\", \"member\"]\n",
        )
        .unwrap();
        assert_eq!(c.feedback.roles, ["admin", "member"]);
    }

    #[test]
    fn a_kiosk_session_lasts_ninety_seconds_unless_set_and_within_bounds() {
        assert_eq!(Config::default().kiosk.idle_secs, 90);
        assert_eq!(
            Config::parse("[kiosk]\nidle_secs = 45\n")
                .unwrap()
                .kiosk
                .idle_secs,
            45
        );
        for bad in ["14", "3601", "0"] {
            let e = parse_err(&format!("[kiosk]\nidle_secs = {bad}\n"));
            assert_eq!(e.key, "kiosk.idle_secs", "{bad}");
        }
        let e = env_err(&[("POP_KIOSK_IDLE_SECS", "a minute")]);
        assert_eq!(e.key, "POP_KIOSK_IDLE_SECS");
    }

    #[test]
    fn a_printer_is_held_for_its_line_five_minutes_unless_set() {
        assert_eq!(Config::default().kiosk.turn_hold_secs, 300);
        assert_eq!(
            Config::parse("[kiosk]\nturn_hold_secs = 120\n")
                .unwrap()
                .kiosk
                .turn_hold_secs,
            120
        );
        for bad in [59, 3601] {
            let e = parse_err(&format!("[kiosk]\nturn_hold_secs = {bad}\n"));
            assert_eq!(e.key, "kiosk.turn_hold_secs", "{bad}");
        }
        let e = env_err(&[("POP_KIOSK_TURN_HOLD_SECS", "a while")]);
        assert_eq!(e.key, "POP_KIOSK_TURN_HOLD_SECS");
    }

    #[test]
    fn any_member_says_a_bed_is_cleared_unless_set_to_admins() {
        assert_eq!(Config::default().kiosk.bed_cleared_by, BedClearedBy::Member);
        assert_eq!(
            Config::parse("[kiosk]\nbed_cleared_by = \"admin\"\n")
                .unwrap()
                .kiosk
                .bed_cleared_by,
            BedClearedBy::Admin
        );
        assert!(Config::parse("[kiosk]\nbed_cleared_by = \"anyone\"\n").is_err());
        let e = env_err(&[("POP_KIOSK_BED_CLEARED_BY", "anyone")]);
        assert_eq!(e.key, "POP_KIOSK_BED_CLEARED_BY");
        for (v, want) in [
            ("admin", BedClearedBy::Admin),
            ("member", BedClearedBy::Member),
        ] {
            let from_env = Config::load(None, |k| {
                (k == "POP_KIOSK_BED_CLEARED_BY").then(|| v.to_owned())
            })
            .unwrap();
            assert_eq!(from_env.kiosk.bed_cleared_by, want, "{v}");
        }
    }

    #[test]
    fn owner_names_on_the_public_stream_are_off_unless_said() {
        assert!(!Config::default().public.owner_names, "private by default");
        assert!(
            Config::parse("[public]\nowner_names = true\n")
                .unwrap()
                .public
                .owner_names
        );
        let c = Config::load(None, |k| {
            (k == "POP_PUBLIC_OWNER_NAMES").then(|| "true".to_owned())
        })
        .unwrap();
        assert!(c.public.owner_names);
        let e = env_err(&[("POP_PUBLIC_OWNER_NAMES", "yes")]);
        assert_eq!(e.key, "POP_PUBLIC_OWNER_NAMES");
    }

    #[test]
    fn guides_settings_come_from_the_file_or_the_environment() {
        let c = Config::parse("[guides]\nlicense = \"CC BY-SA 4.0\"\nindexable = true\n").unwrap();
        assert_eq!(c.guides.license, "CC BY-SA 4.0");
        assert!(c.guides.indexable);
        assert!(
            !Config::default().guides.indexable,
            "not indexed unless said"
        );
        let e = env_err(&[("POP_GUIDES_INDEXABLE", "yes")]);
        assert_eq!(e.key, "POP_GUIDES_INDEXABLE");
        let c = Config::load(None, |k| match k {
            "POP_GUIDES_INDEXABLE" => Some("true".to_owned()),
            "POP_GUIDES_LICENSE" => Some("CC BY 4.0".to_owned()),
            _ => None,
        })
        .unwrap();
        assert!(c.guides.indexable);
        assert_eq!(c.guides.license, "CC BY 4.0");
    }

    #[test]
    fn a_file_may_leave_bams_token_to_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pop.toml");
        std::fs::write(
            &path,
            "[bam]\nurl = \"https://bam.example.org\"\ncategory = \"c1\"\n",
        )
        .unwrap();
        let c = Config::load(Some(&path), |k| {
            (k == "POP_BAM_TOKEN").then(|| "bam_x".to_owned())
        })
        .unwrap();
        assert_eq!(c.bam.token, "bam_x");
    }

    #[test]
    fn a_renamed_bam_field_is_used_and_an_empty_one_named() {
        let c = Config::parse("[bam.fields]\nconnection = \"link\"\n").unwrap();
        assert_eq!(c.bam.fields.connection, "link");
        assert_eq!(
            c.bam.fields.address, "address",
            "the rest keep their defaults"
        );
        let e =
            Config::load(None, |k| (k == "POP_BAM_FIELDS_ADDRESS").then(String::new)).unwrap_err();
        assert_eq!(e.key, "bam.fields.address");
    }

    #[test]
    fn a_secrets_key_must_be_32_bytes() {
        let key = |v: &'static str| move |k: &str| (k == "POP_SECRETS_KEY").then(|| v.to_owned());
        assert_eq!(
            Config::load(None, key("dG9vIHNob3J0")).unwrap_err().key,
            "POP_SECRETS_KEY"
        );
        let e = Config::parse("[secrets]\nkey = \"dG9vIHNob3J0\"\n")
            .and_then(|c| c.validate_whole().map(|()| c))
            .unwrap_err();
        assert_eq!(e.key, "secrets.key");
        assert!(Config::load(None, key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")).is_ok());
    }
}
