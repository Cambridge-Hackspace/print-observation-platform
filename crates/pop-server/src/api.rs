//! The types the API and the live-update stream carry.
//!
//! The web app's TypeScript types are generated from these (ADR 0001, "Shared
//! types: generated from Rust"), so a type is defined once, here. After changing
//! one, run `tools/gen-types.sh`; `tests/types.rs` fails until the generated
//! files match.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What the server says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Status {
    /// The running build's version, from Cargo.
    pub version: String,
    /// The newest database migration applied.
    #[ts(type = "number")]
    pub schema_version: i64,
    /// The address phones reach POP at, when it is set (#49).
    pub public_url: Option<String>,
}

/// Everything a screen shows, at one moment. A screen that receives one
/// replaces its state with it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct Snapshot {
    pub status: Status,
    /// The tower's printers, by name (#49).
    pub printers: Vec<TowerPrinter>,
    /// What the group chat was told about each printer that needs a hand
    /// (#55).
    pub told: Vec<GroupNotice>,
    /// The filament on the shelf (#77), when POP reads it from BAM!.
    pub filament: Option<FilamentStock>,
}

/// A notice Discord has from POP about a printer that needs a hand (#55), so
/// its screen can show what the group chat saw. Only one Discord took: a
/// notice that was never posted is not shown as if it were. It goes when the
/// printer no longer needs a hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct GroupNotice {
    /// The printer's BAM! id.
    pub printer: String,
    pub text: String,
    /// When Discord took it, in seconds since 1970.
    #[ts(type = "number")]
    pub at: i64,
    /// The same notice with no one named in it: what the public stream says
    /// when owners' names are not to go out on it (#134). Never sent itself.
    #[serde(skip)]
    #[ts(skip)]
    pub without_owner: String,
}

/// `GET /api/printers/{bam_id}/training`: whether the signed-in member may
/// use a printer, by its training (#17), and if not, why, in words for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PrinterTraining {
    pub may_use: bool,
    pub reason: Option<String>,
}

/// How a print's plate, by the printer model its slicer wrote, fits a
/// printer, by the model BAM! gives it (#24).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ModelFit {
    /// The same model, as the two are written.
    Same,
    /// A model an admin said is this printer's.
    Alias,
    /// Sliced for another printer.
    Other,
    /// The file does not say what it was sliced for.
    FileSaysNone,
    /// BAM! does not say what model the printer is.
    PrinterSaysNone,
}

impl ModelFit {
    /// Whether the file was sliced for this printer: the same model, or one
    /// an admin said is.
    pub fn fits(self) -> bool {
        matches!(self, Self::Same | Self::Alias)
    }
}

/// One plate's fit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PlateFit {
    pub index: u32,
    pub fit: ModelFit,
}

/// `GET /api/prints/{id}/printers` (#24): each printer on the tower, and
/// how each of the print's plates fits it. Printers every plate fits come
/// first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PrintPrinter {
    /// Its BAM! id.
    pub id: String,
    pub name: String,
    /// Its model, as BAM! gives it.
    pub model: Option<String>,
    pub plates: Vec<PlateFit>,
    /// Every plate was sliced for it.
    pub fits: bool,
}

/// An admin's word that a model a slicer writes is a printer's model (#24):
/// slicers name the same printer differently.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ModelAlias {
    #[ts(type = "number")]
    pub id: i64,
    /// As a slicer writes it: "ENDER3V2".
    pub file_model: String,
    /// As BAM! gives the printer's: "Ender-3 V2".
    pub printer_model: String,
    #[ts(type = "number")]
    pub created_at: i64,
}

/// `POST /api/admin/model-aliases`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewModelAlias {
    pub file_model: String,
    pub printer_model: String,
}

/// A model in waiting prints that no printer on the tower fits, and how
/// many waiting prints name it: what an admin may want an alias for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct UnmatchedModel {
    pub file_model: String,
    #[ts(type = "number")]
    pub prints: i64,
}

/// `GET /api/admin/models` (#24): the aliases, the models of the printers
/// on the tower, and the models waiting prints name that none fits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PrinterModels {
    pub aliases: Vec<ModelAlias>,
    pub printers: Vec<String>,
    pub unmatched: Vec<UnmatchedModel>,
}

/// A printer the tower runs, as every screen shows it (#49).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct TowerPrinter {
    /// Its BAM! id.
    pub id: String,
    pub name: String,
    /// As its driver last reported; offline when POP has no driver for it.
    pub state: pop_printers::PrinterState,
    /// Whether POP has a driver for how this printer connects. When it has
    /// not (a Bambu printer whose access code POP lacks), the printer is listed but
    /// always reads offline.
    pub watched: bool,
    /// What it prints with, from BAM!.
    pub materials: Vec<String>,
    /// The training it needs, from BAM!, if any.
    pub training: Option<String>,
    /// Whether it has a camera a member can watch (#61): one in BAM!, and a
    /// go2rtc to serve it.
    pub camera: bool,
    /// The print on its bed, until someone says it is cleared (#36, #47);
    /// none when the bed is clear. Its owner is named as the job's is.
    pub on_bed: Option<OnBed>,
    /// Who waits for it (#46), when anyone does.
    pub line: Option<Line>,
    /// Where it is on the drawing of its print (#95), when POP sent the
    /// print and has a drawing of it: `GET /api/printers/{id}/drawing`.
    pub drawing: Option<DrawingNow>,
}

/// Where a printer is on the drawing of its print (#95).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
pub struct DrawingNow {
    /// The layer it is on, from 0, of `layers`.
    pub layer: u32,
    pub layers: u32,
    /// How far along that layer, by length, from 0 to 1.
    pub fraction: f32,
    /// The nozzle's place on the bed in millimetres, when its place in the
    /// file says.
    pub nozzle: Option<[f32; 2]>,
    /// Reckoned from its layer or its progress, not its place in the file:
    /// the screens say it is approximate.
    pub approximate: bool,
    /// It isn't printing, or says it is while its place in the file stands
    /// still: the drawing stops and dims.
    pub stopped: bool,
}

/// A busy printer's line (#46).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Line {
    /// How many wait, not counting whose turn it is.
    pub waiting: u32,
    /// Whose turn it is, when the printer is held for someone.
    pub turn: Option<Turn>,
}

/// The printer is held for someone (#46).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Turn {
    /// Whose turn, named as a print's owner is.
    pub owner: String,
    /// Held until then.
    #[ts(type = "number")]
    pub until: i64,
}

/// A check that can stop a print being sent (#43, #44).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    /// Is the member trained on this printer (#17)?
    Training,
    /// Does the printer take the print's filament?
    Material,
    /// Was the file sliced for this printer (#24)?
    Model,
    /// Is the last print off the bed (#36)?
    BedCleared,
    /// Does the shelf have enough of the print's filament (#78)?
    Filament,
}

/// What a check does when it fails (#43).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CheckMode {
    /// Not run.
    Off,
    /// Shown to the member, who may carry on; carrying on is audited.
    Warn,
    /// Stops the print.
    Block,
}

/// One check's result, for the member (#43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PrintCheck {
    pub check: CheckKind,
    pub mode: CheckMode,
    pub passed: bool,
    /// Why, in words a member understands, naming the check: "Training: you
    /// need Prusa training for this printer."
    pub reason: String,
}

/// Every check for sending a print to a printer (#43): whether it may go,
/// and what the member is warned of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CheckVerdict {
    /// Every check that ran, failed or not, in a fixed order.
    pub results: Vec<PrintCheck>,
    /// A check set to block failed: it may not go.
    pub blocked: bool,
    /// A check set to warn failed: the member may carry on, and that is
    /// audited.
    pub warned: bool,
}

/// A check's setting, tower-wide or for one printer (#43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CheckSetting {
    pub check: CheckKind,
    pub mode: CheckMode,
}

/// A printer's own setting for a check, over the tower's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CheckOverride {
    /// The printer's BAM! id.
    pub printer: String,
    pub check: CheckKind,
    pub mode: CheckMode,
}

/// `GET /api/admin/checks` (#43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CheckSettings {
    /// Every check, tower-wide.
    pub tower: Vec<CheckSetting>,
    pub overrides: Vec<CheckOverride>,
}

/// `PUT /api/admin/checks/{check}` and
/// `PUT /api/admin/printers/{bam_id}/checks/{check}`: a check's mode. For a
/// printer, null takes its own setting away, so the tower's applies.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewCheckMode {
    pub mode: Option<CheckMode>,
}

/// Prints sent through POP since a time (#88).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct Numbers {
    #[ts(type = "number")]
    pub started: i64,
    /// Of those, the ones whose printer stopped for a hand.
    #[ts(type = "number")]
    pub needed_hand: i64,
    /// Filament, as their files said they would use: what is known of it.
    pub grams: f64,
}

/// `GET /api/admin/numbers` (#88): today, and the past week.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct TodaysNumbers {
    pub today: Numbers,
    pub week: Numbers,
}

/// A print on a printer's bed (#36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct OnBed {
    /// The print, as its driver named it, when it did.
    pub job: Option<pop_printers::Job>,
    /// When POP first saw it there.
    #[ts(type = "number")]
    pub since: i64,
}

/// One message on the live-update stream (`GET /api/events`).
///
/// Serialized as `{"type": "...", "data": ...}`, so the web app can switch on
/// `type` without guessing. A `snapshot` replaces a screen's state; every
/// other event changes part of it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerEvent {
    /// Everything, at once: sent to a screen that connects, to one that
    /// reconnects too late to catch up, and to one that falls behind.
    Snapshot(Snapshot),
    /// The server's status changed.
    Status(Status),
    /// A printer's state changed, or the tower gained or lost one: every
    /// printer, by name (#49).
    Printers(Vec<TowerPrinter>),
    /// What the group chat has been told changed: every notice still standing,
    /// by printer (#55).
    Told(Vec<GroupNotice>),
    /// The filament on the shelf changed (#77): all of it.
    Filament(FilamentStock),
}

/// `GET /healthz`: whether each part POP depends on is working.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Health {
    /// Every check passed.
    pub ok: bool,
    /// Each check by name: `database`, and each configured integration.
    pub checks: BTreeMap<String, CheckResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CheckResult {
    pub ok: bool,
    /// What is wrong, in a sentence, when it is not ok.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// What an account may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Member,
    Admin,
}

/// An account, as the API shows it. Never its password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct User {
    #[ts(type = "number")]
    pub id: i64,
    pub username: String,
    pub name: String,
    pub role: Role,
}

/// `POST /api/printers/{bam_id}/report`: something looks wrong (#63).
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewReport {
    /// What looks wrong, in a few words; may be empty.
    #[serde(default)]
    pub note: String,
}

/// What became of a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ReportTaken {
    /// The group chat is told now; false when someone flagged the same
    /// printer a few minutes ago, and it was told then.
    pub told: bool,
}

/// What a piece of feedback is (#96).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackKind {
    Bug,
    Suggestion,
    Question,
}

/// Where feedback was filed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    Kiosk,
    Phone,
    Desk,
}

/// `POST /api/feedback`: a report, its annotated screenshot, and what the
/// screen knew. Everything in it goes into a public issue.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewFeedback {
    pub kind: FeedbackKind,
    pub title: String,
    pub description: String,
    pub device: Device,
    /// The screenshot, redacted and annotated, as a PNG in base64.
    pub screenshot: String,
    /// What the screen knew: its route, viewport, recent console errors and
    /// failed requests. Scrubbed again on the server.
    #[ts(type = "Record<string, unknown>")]
    pub context: serde_json::Value,
}

/// Where a report stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackState {
    /// Kept, and being sent; tried again while GitHub cannot be reached.
    Pending,
    /// Filed: the issue exists.
    Sent,
    /// GitHub refused it, and trying again will not help.
    Failed,
}

/// `GET /api/feedback/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct FeedbackStatus {
    pub id: String,
    pub state: FeedbackState,
    /// The issue, once filed.
    pub issue_url: Option<String>,
}

/// `GET /api/feedback`: whether this person can file feedback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct FeedbackSettings {
    /// Feedback is configured.
    pub enabled: bool,
    /// And this person may file it.
    pub allowed: bool,
    /// How many reports a person may file in an hour.
    pub per_hour: u32,
}

/// `POST /api/session`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct SignIn {
    pub username: String,
    pub password: String,
}

/// `POST /api/admin/users`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewUser {
    pub username: String,
    pub name: String,
    pub role: Role,
    pub password: String,
}

/// `PUT /api/admin/users/{id}/password`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewPassword {
    pub password: String,
}

/// `PUT /api/admin/users/{id}/role`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewRole {
    pub role: Role,
}

/// An account as an admin manages it (#90): who it is, whether it can sign
/// in, and the training it holds here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Account {
    #[ts(type = "number")]
    pub id: i64,
    pub username: String,
    pub name: String,
    pub role: Role,
    /// False once deactivated: signed out, and cannot sign in.
    pub active: bool,
    /// Training held, as a printer's BAM! training field names it, sorted.
    pub training: Vec<String>,
}

/// `PUT /api/admin/users/{id}/name`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewName {
    pub name: String,
}

/// `PUT /api/admin/users/{id}/active`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewActive {
    pub active: bool,
}

/// `PUT /api/admin/users/{id}/training`: every training it holds, replacing
/// what it held.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewTraining {
    pub training: Vec<String>,
}

/// What an audit entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AuditKind {
    SignedIn,
    SignInFailed,
    SignedOut,
    UserCreated,
    PasswordReset,
    RoleChanged,
    /// A printer's LAN access code was entered in POP (never the code).
    AccessCodeSet,
    /// A camera's login was entered in POP (never the password) (#150).
    CameraLoginSet,
    /// A camera's login was removed from POP.
    CameraLoginCleared,
    /// A printer's own login was entered in POP (never the secret) (#29, #30).
    PrinterLoginSet,
    /// A printer's own login was removed from POP.
    PrinterLoginCleared,
    /// Someone made a personal API key (never the key) (#13).
    ApiKeyCreated,
    /// Someone revoked one of their API keys.
    ApiKeyRevoked,
    /// An admin enrolled a kiosk (#12).
    KioskEnrolled,
    /// An admin revoked a kiosk.
    KioskRevoked,
    /// An admin set or cleared a kiosk's card reader (#19).
    KioskReaderSet,
    /// The updater looked for a release (#148).
    UpdateChecked,
    /// The updater found one, and waited: a print, or outside its hours.
    UpdateWaited,
    /// The updater downloaded a release and its signatures checked.
    UpdateDownloaded,
    /// The updater refused a release: its signatures or sums did not check.
    UpdateRefused,
    /// The updater put a new release in, and it passed its health check.
    UpdateApplied,
    /// A new release failed its health check, and the updater put the one
    /// before it back.
    UpdateRolledBack,
    /// The updater could not do what it set out to.
    UpdateFailed,
    /// A printer from BAM! was added to the tower.
    PrinterAdded,
    /// An admin said a printer in BAM! is not one for the tower.
    PrinterDeclined,
    /// A printer archived in BAM! was retired from the tower.
    PrinterRetired,
    /// An admin set the group's Discord webhook (never the URL itself).
    WebhookSet,
    /// An admin removed the group's Discord webhook.
    WebhookCleared,
    /// An admin sent a test message to the group.
    WebhookTested,
    /// An admin wrote a new guide.
    GuideCreated,
    /// An admin edited, renamed, published or unpublished a guide, or added
    /// an image to it.
    GuideEdited,
    /// An admin linked a guide to an error the catalog knows, or unlinked it.
    ErrorGuideLinked,
    /// An admin changed an account's name.
    NameChanged,
    /// An admin deactivated an account, signing it out.
    AccountDeactivated,
    /// An admin reactivated an account.
    AccountReactivated,
    /// An admin changed the training an account holds.
    TrainingChanged,
    /// Feedback was filed on GitHub as an issue (#96); the summary has its URL.
    FeedbackFiled,
    /// Someone watching flagged that something looks wrong with a printer
    /// (#63), and the group chat was told.
    ProblemReported,
    /// A member's print was stored, to wait until they send it (#40).
    PrintStored,
    /// A waiting print was deleted, by its owner or an admin.
    PrintDeleted,
    /// A print waited unsent longer than prints.keep_days: its file was
    /// deleted and its owner told.
    PrintExpired,
    /// An admin said a model a slicer writes is a printer's model (#24).
    ModelAliasAdded,
    /// An admin took such an alias away.
    ModelAliasRemoved,
    /// Someone said a printer's bed is cleared (#47).
    BedCleared,
    /// An admin set how a check behaves, tower-wide or for a printer (#43).
    CheckModeSet,
    /// A member sent a print past a check that warned (#43).
    ChecksOverridden,
    /// A member sent a print to a printer, and it started (#45).
    PrintSent,
    /// An admin set a setting on the desk, or set it back (#89).
    SettingChanged,
    /// A spool was weighed back in, and BAM! told its weight (#79).
    SpoolWeighed,
    /// An admin withdrew a member's request for a color (#81).
    RequestWithdrawn,
    /// An admin linked a request to its Throne wishlist item, or unlinked
    /// it (#82).
    RequestLinked,
    /// An admin ordered a funded request (#85).
    RequestOrdered,
    /// A request came, and is on the shelf (#85).
    RequestReceived,
    /// An admin added a spool to BAM!'s filament from POP (#259).
    SpoolAdded,
    /// A kind this build does not know, written by a newer POP. Shown, never
    /// hidden.
    Other,
}

/// One entry of the audit log (#8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AuditEntry {
    #[ts(type = "number")]
    pub id: i64,
    /// Seconds since the Unix epoch.
    #[ts(type = "number")]
    pub at: i64,
    /// Who acted; absent for the command line or no one signed in.
    #[ts(type = "number | null")]
    pub actor_id: Option<i64>,
    pub actor_name: Option<String>,
    pub kind: AuditKind,
    pub printer: Option<String>,
    /// The account it concerned.
    #[ts(type = "number | null")]
    pub subject_id: Option<i64>,
    pub subject_name: Option<String>,
    /// One line a person reads.
    pub summary: String,
}

/// A printer from BAM!, as admins see it (#21).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminPrinter {
    pub bam_id: String,
    pub name: String,
    /// Every field right, every secret held: POP can run it.
    pub ready: bool,
    /// How POP reaches it, as BAM! says, when it says.
    pub connection: Option<String>,
    /// What is wrong, each naming the field. Empty when ready.
    pub problems: Vec<PrinterProblem>,
    /// Whether the tower runs it, or it waits for an admin to say (#23).
    pub tower: TowerState,
    /// The BAM! categories it is in, by name (#86).
    pub categories: Vec<String>,
    /// The training it needs, as BAM! says, if any.
    pub training: Option<String>,
    /// Whether BAM! gives it a camera.
    pub camera: bool,
    /// Whether POP holds its LAN access code (a Bambu printer's).
    pub access_code: bool,
    /// Whether its camera is an address a login can go with (#150): set
    /// in BAM!, and not a Bambu printer's own.
    pub camera_login_fits: bool,
    /// Whether POP holds a login for its camera (#150).
    pub camera_login: bool,
    /// Whether it is reached through a host that may ask for a login of its
    /// own: OctoPrint (an API key) or PrusaLink (a user and password, or a
    /// key) (#29, #30).
    pub printer_login_fits: bool,
    /// Whether POP holds that login, for the address BAM! gives now.
    pub printer_login: bool,
}

/// Whether a printer's camera works, as go2rtc last showed it (#66).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CameraHealth {
    /// go2rtc gave a picture from it.
    Live,
    /// go2rtc has the stream, but could not get a picture from the camera.
    NoPicture,
    /// go2rtc does not have the stream yet; POP adds it at its next look.
    NotInGo2rtc,
    /// Not looked at yet, or go2rtc could not be asked.
    Unknown,
}

/// A printer's camera, as admins see it (#66). Never its address, which may
/// hold the camera's password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminCamera {
    pub bam_id: String,
    pub name: String,
    /// The stream's name in go2rtc; none for a camera POP reads itself (#33).
    pub stream: Option<String>,
    pub health: CameraHealth,
    /// What went wrong, when go2rtc could not be asked.
    pub detail: Option<String>,
}

/// Where a printer from BAM! stands with the tower (#23).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TowerState {
    /// New in BAM!, or back from retirement: waiting for an admin to say.
    Offered,
    Added,
    /// An admin said it is not one for the tower.
    Declined,
    /// Archived in BAM!: out of the tower, its history kept.
    Retired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PrinterProblem {
    /// The BAM! field, as BAM! labels it, with its key.
    pub field: String,
    pub problem: String,
    /// Fixed in POP, not BAM!: a secret POP keeps, entered on the desk.
    pub in_pop: bool,
}

/// `PUT /api/admin/printers/{bam_id}/access-code`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct AccessCode {
    pub access_code: String,
}

/// `PUT /api/admin/printers/{bam_id}/camera-login` (#150). No Debug: it
/// carries a password.
#[derive(Clone, Deserialize, TS)]
pub struct CameraLoginBody {
    /// Empty for a camera that asks for a password only.
    pub username: String,
    pub password: String,
}

/// A print waiting to be sent (#40), or one that expired unsent, as its
/// owner sees it and as admins do.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct Print {
    pub id: String,
    pub owner: PrintOwner,
    /// As it was uploaded.
    pub filename: String,
    pub format: PrintFormat,
    #[ts(type = "number")]
    pub bytes: u64,
    #[ts(type = "number")]
    pub created_at: i64,
    /// When it is deleted if it has not been sent.
    #[ts(type = "number")]
    pub expires_at: i64,
    /// When it expired unsent and its file was deleted. It is listed, to
    /// tell its owner, until they dismiss it.
    #[ts(type = "number | null")]
    pub expired_at: Option<i64>,
    pub plates: Vec<PrintPlate>,
    /// Its owner is sent a personal message when it is done or needs a hand
    /// (#62). Null where POP sends no personal messages (#70), so there is
    /// nothing to ask for.
    pub tell_me: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PrintOwner {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum PrintFormat {
    #[serde(rename = "gcode")]
    Gcode,
    #[serde(rename = "gcode.3mf")]
    Gcode3mf,
    /// Binary G-code (#206).
    #[serde(rename = "bgcode")]
    Bgcode,
}

/// One plate of a print: plain G-code is one plate. What its slicer wrote,
/// each value missing where the file does not say (pop_gcode).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PrintPlate {
    pub index: u32,
    /// The slicer and its version: "PrusaSlicer 2.9.4".
    pub slicer: Option<String>,
    pub printer_model: Option<String>,
    pub nozzles_mm: Vec<f64>,
    #[ts(type = "number | null")]
    pub estimated_seconds: Option<u64>,
    pub filaments: Vec<PrintFilament>,
    pub total_grams: Option<f64>,
    /// Whether the slicer drew a picture of the plate: GET
    /// /api/prints/{id}/plates/{index}/thumbnail.
    pub has_thumbnail: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PrintFilament {
    /// The extruder or slot, from 0.
    pub slot: u32,
    pub material: Option<String>,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub color: Option<String>,
    pub grams: Option<f64>,
}

/// `GET /api/filament`: the spools in BAM!'s filament category (#76), as
/// BAM! last said. POP keeps no stock of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Filament {
    /// Each spool weighed in grams, by material, then color, then name.
    pub spools: Vec<Spool>,
    /// What else is in the category: assets BAM! counts some other way, or
    /// not at all (a spool holder; a spool weighed in metres). None of it is
    /// filament POP can weigh. By name.
    pub unweighed: Vec<String>,
    /// Whether POP is following BAM! live now. When it is not, the spools
    /// are as BAM! last said.
    pub live: bool,
    /// What went wrong reading BAM! last, if the last read did not work.
    pub error: Option<String>,
    /// Whether an admin may add a spool to BAM! from POP (#259): POP's
    /// token needs `assets.write` in the filament's scope, which POP cannot
    /// see, so an admin says so with `[filament] add_spools`.
    pub adding: bool,
}

/// One spool of filament, a BAM! asset whose stock is its grams (#76).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Spool {
    /// Its BAM! asset id.
    pub id: String,
    pub name: String,
    /// "PLA", "PETG": as BAM!'s field says it, as slicers name it.
    pub material: Option<String>,
    pub color: Option<String>,
    pub brand: Option<String>,
    pub bought: Option<Bought>,
    /// Its color, `#RRGGBB`, to draw it with (#77).
    pub swatch: Option<String>,
    /// What the spool weighs empty, in grams (#79).
    #[ts(type = "number | null")]
    pub tare: Option<i64>,
    #[ts(type = "number")]
    pub grams: i64,
    /// Whether BAM! says it is running low.
    pub running_low: bool,
}

/// A spool too light for a print (#78): what the print needs and what the
/// spool has, for the "not enough filament" screen (#54).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FilamentShort {
    /// Its BAM! id.
    pub spool: String,
    pub material: Option<String>,
    pub color: Option<String>,
    /// What the print needs, rounded up.
    #[ts(type = "number")]
    pub needed: i64,
    /// What BAM! says is left on it.
    #[ts(type = "number")]
    pub left: i64,
}

/// `POST /api/filament/{spool}/weigh` (#79): what the scale says of a spool
/// going back on the shelf.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct Weighed {
    /// Grams, as the scale says them.
    #[ts(type = "number")]
    pub grams: i64,
    /// Weighed on its reel: what the spool weighs empty is taken off.
    #[serde(default)]
    pub with_spool: bool,
}

/// A color members have asked the space for (#81), as `GET /api/requests`
/// lists it: newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FilamentRequest {
    #[ts(type = "number")]
    pub id: i64,
    pub material: String,
    pub color: String,
    pub note: String,
    /// Who asked: their name then.
    pub asked_by: String,
    /// When, in seconds since 1970.
    #[ts(type = "number")]
    pub asked_at: i64,
    /// Everyone backing it, the asker first, then in the order they joined.
    pub supporters: Vec<String>,
    /// Whether the member looking backs it; false for no one signed in.
    pub mine: bool,
    /// The item on the space's Throne wishlist it is for, by its exact name
    /// (#82); none until an admin links it.
    pub throne_item: Option<String>,
    /// What that item costs, in cents: the funding goal.
    #[ts(type = "number | null")]
    pub goal_cents: Option<i64>,
    /// What members have chipped in on Throne, in cents (#83).
    #[ts(type = "number")]
    pub raised_cents: i64,
    /// When Throne said it was fully funded, in seconds since 1970.
    #[ts(type = "number | null")]
    pub funded_at: Option<i64>,
    /// When an admin ordered it (#85).
    #[ts(type = "number | null")]
    pub ordered_at: Option<i64>,
    /// When it came, and is on the shelf.
    #[ts(type = "number | null")]
    pub received_at: Option<i64>,
}

/// `POST /api/admin/requests/{id}/received` (#85): it came, as this spool,
/// already in BAM!'s filament; or (#259) as `new`, a spool POP adds to BAM!
/// for it, of the request's material and color. One of the two. With
/// `grams`, the spool named was there already, and POP adds them to it in
/// BAM!.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct Received {
    /// The spool's BAM! id.
    #[serde(default)]
    pub spool: Option<String>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub grams: Option<i64>,
    #[serde(default)]
    pub new: Option<NewSpool>,
}

/// A spool POP adds to BAM!'s filament (#259), as an admin fills it in. Its
/// material and color are the request's when it came for one, or
/// [`AddSpool`]'s.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewSpool {
    /// Its name in BAM!: "PLA Teal 1".
    pub name: String,
    pub brand: Option<String>,
    pub bought: Option<Bought>,
    /// Its color as `#RRGGBB`, to draw it with.
    pub swatch: Option<String>,
    /// What the spool weighs empty, in grams.
    #[ts(type = "number | null")]
    pub tare: Option<i64>,
    /// The grams of filament on it.
    #[ts(type = "number")]
    pub grams: i64,
}

/// `POST /api/admin/filament/spools` (#259): a spool that came without a
/// request, such as the space's own black PLA, added to BAM!'s filament.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct AddSpool {
    pub material: String,
    pub color: String,
    pub spool: NewSpool,
}

/// Throne's events for one item that matched no request (#84), as an admin
/// sees them: `GET /api/admin/throne/unmatched`, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UnmatchedItem {
    /// The item's name as Throne sent it; none for events that name none.
    pub item_name: Option<String>,
    /// How many events.
    #[ts(type = "number")]
    pub events: i64,
    /// What they came to, in cents: contributions' amounts, gifts' prices.
    #[ts(type = "number")]
    pub cents: i64,
    /// Whether one of them said the item was funded.
    pub funded: bool,
    /// The first and the last, in seconds since 1970.
    #[ts(type = "number")]
    pub first_at: i64,
    #[ts(type = "number")]
    pub last_at: i64,
}

/// `POST /api/admin/throne/unmatched/link` (#84): this item is that
/// request's. The request is linked to the item's name, and every event
/// that came for it is taken, in the order it came.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct LinkUnmatched {
    pub item_name: String,
    #[ts(type = "number")]
    pub request: i64,
}

/// `PUT /api/admin/requests/{id}/throne`: link a request to its Throne
/// wishlist item, or (`item` none or empty) unlink it (#82).
#[derive(Debug, Clone, Deserialize, TS)]
pub struct ThroneLink {
    /// The item's name, exactly as Throne has it.
    pub item: Option<String>,
    /// What it costs, in cents.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub goal_cents: Option<i64>,
}

/// `GET /api/wishlist`: where members chip in for requests (#57).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Wishlist {
    /// The space's wishlist on Throne; none where POP knows of none.
    pub url: Option<String>,
}

/// `POST /api/requests`: ask for a color (#81).
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewFilamentRequest {
    pub material: String,
    pub color: String,
    #[serde(default)]
    pub note: String,
}

/// `GET /api/printers/{bam_id}/spool`: the spool on a printer (#78), as
/// the last print sent there said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PrinterSpool {
    /// Its BAM! id; none when no print has said.
    pub spool: Option<String>,
}

/// The filament on the shelf (#77), as every screen is sent it: by material
/// and color, with no spool named. Which spools there are is
/// `GET /api/filament`'s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FilamentStock {
    /// By material, then color.
    pub colors: Vec<StockColor>,
    /// Whether POP follows BAM! live now; when not, this is as BAM! last
    /// said.
    pub live: bool,
}

/// One material in one color, all its spools together (#77).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StockColor {
    pub material: Option<String>,
    pub color: Option<String>,
    /// `#RRGGBB`, the first of its spools that has one.
    pub swatch: Option<String>,
    /// Every spool's grams, added up.
    #[ts(type = "number")]
    pub grams: i64,
    /// How many spools.
    pub spools: u32,
    /// Whether BAM! says any of its spools is running low.
    pub running_low: bool,
    /// Who paid, when every spool says the same.
    pub bought: Option<Bought>,
}

/// Who paid for a spool (#80).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Bought {
    /// From the space's funds: black and white PLA, say.
    Space,
    /// Bought together, through a request (#81).
    Communal,
}

/// One of a person's API keys, as they see it (#13): never the key itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ApiKey {
    #[ts(type = "number")]
    pub id: i64,
    /// What it is for, as its owner named it.
    pub name: String,
    /// Its first characters, to tell it apart.
    pub prefix: String,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number | null")]
    pub last_used_at: Option<i64>,
    /// When it was revoked; it is refused from then on.
    #[ts(type = "number | null")]
    pub revoked_at: Option<i64>,
}

/// `POST /api/keys`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewApiKey {
    pub name: String,
}

/// `POST /api/keys`'s answer: the only time the key itself is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CreatedApiKey {
    pub key: ApiKey,
    pub secret: String,
}

/// `PUT /api/admin/printers/{bam_id}/printer-login` (#29, #30): an API key,
/// or a user and password for PrusaLink on the printer itself. One or the
/// other, never both.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct PrinterLoginBody {
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

/// `GET /api/updater/quiet` (#148): for the updater, from this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct UpdaterQuiet {
    /// The running version, `0.1.0`.
    pub version: String,
    /// No printer is busy with a print: an upgrade may go in.
    pub quiet: bool,
    /// The printers busy with a print, by name.
    pub busy: Vec<String>,
}

/// `GET /api/admin/updater` (#148).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct UpdaterStatus {
    /// The running version, `0.1.0`.
    pub running: String,
    /// The last thing the updater did, if it has done anything.
    pub last: Option<UpdaterEvent>,
}

/// One thing the updater did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct UpdaterEvent {
    /// Unix seconds.
    #[ts(type = "number")]
    pub at: i64,
    /// `checked`, `waiting`, `downloaded`, `refused`, `applied`,
    /// `rolled_back` or `failed`.
    pub kind: String,
    /// The release it concerned, `v0.2.0`.
    pub version: Option<String>,
    pub summary: String,
}

/// `GET /api/session` (#12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SessionInfo {
    pub user: User,
    /// At a kiosk: how long the session lasts with the screen left alone, in
    /// seconds. None elsewhere.
    pub idle_secs: Option<u32>,
}

/// `POST /api/admin/kiosks` (#12): make this browser a kiosk.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct NewKiosk {
    /// What to call it on the desk: "The tower".
    pub name: String,
}

/// An enrolled kiosk, as the desk lists it (#12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Kiosk {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    /// Unix seconds.
    #[ts(type = "number")]
    pub enrolled_at: i64,
    pub revoked: bool,
    /// Its last check-in, in Unix seconds, and the address it came from.
    #[ts(type = "number | null")]
    pub last_seen_at: Option<i64>,
    pub last_address: Option<String>,
    /// The CS:S resource its card reader is (#19), if it has one.
    pub card_resource: Option<String>,
}

/// `PUT /api/admin/kiosks/{id}/card-reader` (#19): the CS:S resource a
/// kiosk's card reader is, as the reader names it; empty for none.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct KioskCardReader {
    pub resource: String,
}

/// The body of every API error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ApiError {
    pub error: String,
}

/// `GET /api/admin/notify`: where group notices go (#68).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct NotifySettings {
    /// The Discord webhook, without its token; none when unset.
    pub discord_webhook: Option<String>,
}

/// `PUT /api/admin/notify/discord`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DiscordWebhook {
    /// As Discord's channel settings copy it.
    pub webhook_url: String,
}

/// A guide (#71): steps and yes/no flowcharts, as every viewer reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct Guide {
    /// Stable, for links: `stringing-on-petg`.
    pub slug: String,
    pub title: String,
    pub status: GuideStatus,
    /// One sentence on what it fixes.
    pub summary: String,
    /// The id of the step it starts at.
    pub start: String,
    pub steps: Vec<GuideStep>,
}

/// Whether members and the public see a guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GuideStatus {
    Draft,
    Published,
}

/// One step: something to do, or a yes/no question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GuideStep {
    /// Unique in the guide: `dry-it`.
    pub id: String,
    /// What to do, or the question.
    pub title: String,
    /// More words, if any.
    #[serde(default)]
    pub body: String,
    /// An image of this guide's, by id.
    #[serde(default)]
    pub image: Option<String>,
    pub then: Then,
}

/// Where a step leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Then {
    /// The end: this step says what to do.
    Done,
    /// On to another step.
    Next { step: String },
    /// A yes/no question: each answer leads to a step.
    Question { yes: String, no: String },
}

/// A guide, in a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct GuideSummary {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub status: GuideStatus,
    /// Published, with edits members don't see yet (#74).
    pub changed: bool,
    #[ts(type = "number")]
    pub updated_at: i64,
}

/// `GET /api/admin/guides/{slug}`: a guide as it is being edited (#74).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AdminGuide {
    #[serde(flatten)]
    pub guide: Guide,
    /// Published, with edits members don't see yet.
    pub changed: bool,
}

/// One thing wrong with a guide, naming the step when it is one step's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct GuideProblem {
    pub step: Option<String>,
    pub problem: String,
}

/// `422` for a guide that cannot be kept: everything wrong with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct GuideProblems {
    pub error: String,
    pub problems: Vec<GuideProblem>,
}

/// `POST /api/admin/guides/{slug}/images`: an image, in base64, since every
/// request that changes something is JSON (#7).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NewGuideImage {
    /// image/png, image/jpeg or image/webp.
    pub content_type: String,
    pub data_base64: String,
}

/// An image kept for a guide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct GuideImage {
    pub id: String,
}

/// `GET /api/public/guides/{slug}`: a published guide, for anyone (#94).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PublicGuide {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub start: String,
    pub steps: Vec<GuideStep>,
    /// The license it is offered under, when one is set.
    pub license: Option<String>,
}

/// `GET /api/public/guides`: the published guides, by title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PublicGuideList {
    pub guides: Vec<PublicGuideSummary>,
    pub license: Option<String>,
}

/// A published guide, in the public list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PublicGuideSummary {
    pub slug: String,
    pub title: String,
    pub summary: String,
}

/// An error the catalog knows, and the guide that fixes it (#73).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ErrorGuide {
    /// The catalog entry's stable key.
    pub key: String,
    pub words: String,
    pub source: String,
    /// The guide's slug, when one is linked.
    pub guide: Option<String>,
}

/// `PUT /api/admin/error-guides/{key}`: link a guide, or none.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct LinkGuide {
    pub guide: Option<String>,
}

/// How a member's personal messages reach them (#70).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MessagesVia {
    /// CS:S's relay: they choose where and which in CS:S, and POP keeps no
    /// address.
    Relay,
    /// POP's own email, to the address they confirm here.
    Email,
    /// POP sends none.
    None,
}

/// `GET /api/me/messages`: how a member's messages reach them (#70).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct MyMessages {
    pub via: MessagesVia,
    /// With the relay, whose: "CS:S".
    pub relay: Option<String>,
    /// By email, the address they gave, if any.
    pub email: Option<MyEmail>,
    /// By email, each kind and whether they want it. Empty otherwise.
    pub kinds: Vec<MessageKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct MyEmail {
    pub address: String,
    /// They followed the link POP sent there; until then, nothing is sent.
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct MessageKind {
    /// `print.done`.
    pub kind: String,
    /// "Your print is done".
    pub label: String,
    pub wanted: bool,
}

/// `PUT /api/me/messages/email`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct NewEmail {
    pub address: String,
}

/// `POST /api/messages/confirm`: the token from the link POP emailed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct ConfirmEmail {
    pub token: String,
}

/// `PUT /api/me/messages/kinds/{kind}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
pub struct WantKind {
    pub wanted: bool,
}

/// `GET /api/push/key`: POP's key, for a phone to subscribe for alerts
/// with (#70): uncompressed P-256, base64url.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct PushKey {
    pub key: String,
}

/// `POST /api/me/push`: a phone's push subscription, as the browser's
/// `PushSubscription.toJSON()` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct PushSubscription {
    pub endpoint: String,
    pub keys: PushKeys,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct PushKeys {
    /// The phone's P-256 key, base64url.
    pub p256dh: String,
    /// Its 16-byte auth secret, base64url.
    pub auth: String,
}

/// `DELETE /api/me/push`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
pub struct PushUnsubscribe {
    pub endpoint: String,
}
