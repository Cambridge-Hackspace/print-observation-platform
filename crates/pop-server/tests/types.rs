//! The web app's types, in `web/src/lib/generated`, are generated from the
//! server's (ADR 0001). This fails when they no longer match, and names the
//! command that brings them back in line: `tools/gen-types.sh`, which runs this
//! with `POP_WRITE_TYPES=1`.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use pop_server::api::{
    AccessCode, Account, AdminCamera, AdminPrinter, ApiError, AuditEntry, AuditKind, CameraHealth,
    Device, DiscordWebhook, ErrorGuide, FeedbackKind, FeedbackSettings, FeedbackState,
    FeedbackStatus, Guide, GuideImage, GuideProblems, GuideSummary, Health, LinkGuide, NewActive,
    NewFeedback, NewGuideImage, NewName, NewPassword, NewReport, NewRole, NewTraining, NewUser,
    NotifySettings, PublicGuide, PublicGuideList, ReportTaken, Role, ServerEvent, SignIn, Snapshot,
    Status, TowerPrinter, TowerState, UpdaterStatus, User,
};
use pop_server::api::{
    ApiKey, CheckSettings, CheckVerdict, CreatedApiKey, Kiosk, KioskCardReader, NewApiKey,
    NewCheckMode, NewKiosk, NewModelAlias, Print, PrintPrinter, PrinterModels, PrinterTraining,
    SessionInfo,
};
use pop_server::api::{
    Bought, Filament, FilamentRequest, FilamentShort, FilamentStock, NewFilamentRequest,
    PrinterSpool, Spool, StockColor, Weighed,
};
use pop_server::card_sign_in::{KioskTap, TapView};
use ts_rs::TS;

fn generated_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/lib/generated")
}

/// Every type the API carries. A type missing here has no TypeScript twin; the
/// web app then fails to build against it, which is the second oracle.
fn export(dir: &Path) {
    Status::export_all_to(dir).unwrap();
    ServerEvent::export_all_to(dir).unwrap();
    Snapshot::export_all_to(dir).unwrap();
    ApiError::export_all_to(dir).unwrap();
    Health::export_all_to(dir).unwrap();
    Role::export_all_to(dir).unwrap();
    AuditKind::export_all_to(dir).unwrap();
    AuditEntry::export_all_to(dir).unwrap();
    AdminPrinter::export_all_to(dir).unwrap();
    PrinterTraining::export_all_to(dir).unwrap();
    // "Something looks wrong" (#63).
    NewReport::export_all_to(dir).unwrap();
    ReportTaken::export_all_to(dir).unwrap();
    // Feedback (#96).
    NewFeedback::export_all_to(dir).unwrap();
    FeedbackStatus::export_all_to(dir).unwrap();
    FeedbackSettings::export_all_to(dir).unwrap();
    FeedbackState::export_all_to(dir).unwrap();
    FeedbackKind::export_all_to(dir).unwrap();
    Device::export_all_to(dir).unwrap();
    // Cameras (#66).
    AdminCamera::export_all_to(dir).unwrap();
    CameraHealth::export_all_to(dir).unwrap();
    TowerState::export_all_to(dir).unwrap();
    TowerPrinter::export_all_to(dir).unwrap();
    // Filament from BAM! (#76).
    Filament::export_all_to(dir).unwrap();
    Spool::export_all_to(dir).unwrap();
    Bought::export_all_to(dir).unwrap();
    // The stock every screen is sent (#77).
    FilamentStock::export_all_to(dir).unwrap();
    StockColor::export_all_to(dir).unwrap();
    // Using filament when a print is sent (#78).
    FilamentShort::export_all_to(dir).unwrap();
    PrinterSpool::export_all_to(dir).unwrap();
    // Weighing a spool back in (#79).
    Weighed::export_all_to(dir).unwrap();
    // Requesting a color (#81).
    FilamentRequest::export_all_to(dir).unwrap();
    // Linking a request to Throne (#82).
    pop_server::api::ThroneLink::export_all_to(dir).unwrap();
    // Throne events that matched no request (#84).
    pop_server::api::UnmatchedItem::export_all_to(dir).unwrap();
    pop_server::api::LinkUnmatched::export_all_to(dir).unwrap();
    // From funded to on the shelf (#85).
    pop_server::api::Received::export_all_to(dir).unwrap();
    // Adding a spool to BAM! (#259).
    pop_server::api::AddSpool::export_all_to(dir).unwrap();
    // The wishlist the tower shows (#57).
    pop_server::api::Wishlist::export_all_to(dir).unwrap();
    NewFilamentRequest::export_all_to(dir).unwrap();
    AccessCode::export_all_to(dir).unwrap();
    // Guides (#71).
    Guide::export_all_to(dir).unwrap();
    GuideSummary::export_all_to(dir).unwrap();
    GuideProblems::export_all_to(dir).unwrap();
    GuideImage::export_all_to(dir).unwrap();
    NewGuideImage::export_all_to(dir).unwrap();
    PublicGuide::export_all_to(dir).unwrap();
    PublicGuideList::export_all_to(dir).unwrap();
    ErrorGuide::export_all_to(dir).unwrap();
    LinkGuide::export_all_to(dir).unwrap();
    NotifySettings::export_all_to(dir).unwrap();
    DiscordWebhook::export_all_to(dir).unwrap();
    // The printer state model (#25), from pop-printers.
    pop_printers::PrinterState::export_all_to(dir).unwrap();
    pop_printers::Capabilities::export_all_to(dir).unwrap();
    User::export_all_to(dir).unwrap();
    // Signing in through a provider (#14).
    pop_server::sign_in::SignInProvider::export_all_to(dir).unwrap();
    // Personal API keys (#13).
    // Prints waiting to be sent (#40).
    Print::export_all_to(dir).unwrap();
    PrintPrinter::export_all_to(dir).unwrap();
    PrinterModels::export_all_to(dir).unwrap();
    NewModelAlias::export_all_to(dir).unwrap();
    CheckSettings::export_all_to(dir).unwrap();
    CheckVerdict::export_all_to(dir).unwrap();
    pop_server::api::TodaysNumbers::export_all_to(dir).unwrap();
    pop_server::settings::AdminSettings::export_all_to(dir).unwrap();
    pop_server::settings::NewSetting::export_all_to(dir).unwrap();
    pop_server::prints::TellMe::export_all_to(dir).unwrap();
    // Personal messages by email (#70).
    pop_server::api::MyMessages::export_all_to(dir).unwrap();
    pop_server::api::NewEmail::export_all_to(dir).unwrap();
    pop_server::api::ConfirmEmail::export_all_to(dir).unwrap();
    pop_server::api::WantKind::export_all_to(dir).unwrap();
    pop_server::api::PushKey::export_all_to(dir).unwrap();
    pop_server::api::PushSubscription::export_all_to(dir).unwrap();
    pop_server::api::PushUnsubscribe::export_all_to(dir).unwrap();
    pop_server::api::AdminGuide::export_all_to(dir).unwrap();
    NewCheckMode::export_all_to(dir).unwrap();
    pop_server::send::SendPrint::export_all_to(dir).unwrap();
    pop_server::send::SendRefused::export_all_to(dir).unwrap();
    pop_server::send::Sent::export_all_to(dir).unwrap();
    ApiKey::export_all_to(dir).unwrap();
    NewApiKey::export_all_to(dir).unwrap();
    CreatedApiKey::export_all_to(dir).unwrap();
    SignIn::export_all_to(dir).unwrap();
    NewUser::export_all_to(dir).unwrap();
    NewPassword::export_all_to(dir).unwrap();
    NewRole::export_all_to(dir).unwrap();
    Account::export_all_to(dir).unwrap();
    NewName::export_all_to(dir).unwrap();
    NewActive::export_all_to(dir).unwrap();
    NewTraining::export_all_to(dir).unwrap();
    // Automatic upgrades (#148).
    UpdaterStatus::export_all_to(dir).unwrap();
    // Kiosks (#12).
    Kiosk::export_all_to(dir).unwrap();
    NewKiosk::export_all_to(dir).unwrap();
    KioskCardReader::export_all_to(dir).unwrap();
    KioskTap::export_all_to(dir).unwrap();
    TapView::export_all_to(dir).unwrap();
    SessionInfo::export_all_to(dir).unwrap();
}

fn read_dir(dir: &Path) -> BTreeMap<String, String> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|e| e.unwrap())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".ts"))
                .map(|e| {
                    (
                        e.file_name().into_string().unwrap(),
                        fs::read_to_string(e.path()).unwrap(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_web_apps_types_match_the_servers() {
    let fresh = tempfile::tempdir().unwrap();
    export(fresh.path());
    let want = read_dir(fresh.path());
    assert!(!want.is_empty(), "nothing was exported");

    if std::env::var_os("POP_WRITE_TYPES").is_some() {
        let dir = generated_dir();
        for name in read_dir(&dir).keys() {
            if !want.contains_key(name) {
                fs::remove_file(dir.join(name)).unwrap();
            }
        }
        fs::create_dir_all(&dir).unwrap();
        for (name, body) in &want {
            fs::write(dir.join(name), body).unwrap();
        }
        return;
    }

    let have = read_dir(&generated_dir());
    assert_eq!(
        have.keys().collect::<Vec<_>>(),
        want.keys().collect::<Vec<_>>(),
        "web/src/lib/generated has a different set of files from what the server exports; run tools/gen-types.sh"
    );
    for (name, body) in &want {
        assert_eq!(
            &have[name], body,
            "web/src/lib/generated/{name} is stale; run tools/gen-types.sh"
        );
    }
}
