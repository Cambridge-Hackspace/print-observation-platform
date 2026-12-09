# Threat model

What POP lets in, from where; where its secrets live; and what anyone
standing at the kiosk can see and do. Every claim names the test that would
fail if it stopped being true. A claim with no such test is listed under
[Gaps](#gaps), not made here.

`crates/pop-server/tests/threat_model.rs` reads this file. Every test named
here (a Rust file and the test's name, or a web test file and the test's
title in quotes) must exist, so a renamed or deleted test cannot leave a
claim here that nothing enforces.

## Who POP defends against

- **Anyone on the internet**, if POP is reachable from it, for example
  through a reverse proxy for watching from home.
- **Anyone in the space**: members and visitors on its network, and anyone
  who can touch the kiosk.
- **A signed-in member** reaching for an admin's powers.

POP does not defend against someone with a shell on its machine, or with
its configuration or environment. Those hold the keys to everything below.

## Classes, local and online

Who may do what, and from where, is enforced by the server, not by the
screens (#7, #12). There are three classes of permission, each including the
one before it (cal, 2026-11-18, on #12):

- **visibility**: see everything going on, names included;
- **printer**: control printers;
- **admin**: configure the system.

| | not signed in | member | admin |
|---|---|---|---|
| **local**: the kiosk, or a device on the space's network | visibility | printer | admin |
| **online** | none | visibility | admin |

`crates/pop-server/tests/access.rs::the_classes_are_cals_table`,
`crates/pop-server/tests/access.rs::printer_control_is_for_members_at_the_space_and_admins`,
`crates/pop-server/tests/access.rs::every_admin_route_refuses_a_member_at_the_space`.

**What makes a request local.** Both of these, never one alone:
- it began on one of `access.local_networks`;
- an enrolled kiosk has checked in FROM THAT SAME NETWORK within two minutes.

The kiosk confirms from its own side: POP believes the address a check-in
came from, never anything in it, so a mistyped network, a POP moved
elsewhere, or a tunnel to POP's machine grants nothing.
`crates/pop-server/tests/access.rs::the_spaces_network_is_local_only_while_a_kiosk_vouches_for_it`,
`crates/pop-server/tests/access.rs::a_kiosk_vouches_for_its_own_network_only`,
`crates/pop-server/tests/access.rs::outside_this_machine_and_no_address_are_not_local`,
`crates/pop-server/tests/kiosks.rs::a_kiosks_checkin_makes_its_own_network_local`,
`crates/pop-server/tests/kiosks.rs::a_kiosk_cannot_say_where_it_is`.
- POP's own machine is not the space by its address: a tunnel to it once
  counted as local, and no longer does.
  `crates/pop-server/src/access.rs::tests::this_machine_is_not_the_space_by_itself`.
- With no peer address at all, a request is not local: the check fails
  closed. `crates/pop-server/src/access.rs::tests::no_peer_address_is_remote`.
- An IPv4 address carried in IPv6 is matched as IPv4.
  `crates/pop-server/src/access.rs::tests::an_ipv4_address_carried_in_ipv6_matches_its_network`.

**Kiosks.** An admin enrols a kiosk once, from its own browser. Its credential
is a random token in an `HttpOnly`, `SameSite=Strict` cookie sent only to the
check-in, kept by POP only as its SHA-256; a session is not one, and a revoked
kiosk vouches for nothing from that moment. A check-in is not an audit entry;
enrolling and revoking are.
`crates/pop-server/tests/kiosks.rs::an_admin_enrolls_a_kiosk_whose_credential_pop_keeps_only_as_a_hash`,
`crates/pop-server/tests/kiosks.rs::a_checkin_without_a_kiosks_credential_counts_for_nothing`,
`crates/pop-server/tests/kiosks.rs::a_revoked_kiosk_vouches_for_nothing_at_once`,
`crates/pop-server/tests/kiosks.rs::a_checkin_is_not_an_audit_entry`.

**Proxies.** Forwarding headers (`Forwarded`, `X-Forwarded-For`) are
believed only from `access.trusted_proxies`.
- From any other peer they make the request remote, and a kiosk's check-in
  through one has no address at all.
  `crates/pop-server/src/access.rs::tests::forwarding_headers_from_an_untrusted_peer_make_a_request_remote`,
  `crates/pop-server/tests/access.rs::forwarding_headers_count_only_from_a_trusted_proxy_and_only_one_kind`.
- From a trusted proxy, the client is the rightmost address that no trusted
  proxy added. Addresses to its left were written by the client and are
  ignored.
  `crates/pop-server/src/access.rs::tests::a_trusted_proxy_passes_on_where_the_request_began`,
  `crates/pop-server/src/access.rs::tests::a_client_cannot_claim_to_be_local_through_a_trusted_proxy`,
  `crates/pop-server/src/access.rs::tests::a_chain_of_trusted_proxies_is_walked_back_to_the_client`.
- A chain of nothing but trusted proxies is remote, and so is a header that
  cannot be read.
  `crates/pop-server/src/access.rs::tests::a_chain_of_nothing_but_trusted_proxies_is_remote`,
  `crates/pop-server/src/access.rs::tests::a_forwarding_header_that_cannot_be_read_is_remote`.
- A request carrying both headers is remote, because a client could have
  written either one.
  `crates/pop-server/src/access.rs::tests::a_request_with_both_forwarding_headers_is_remote`.

**The route table.** Every route declares what it needs, and the router is
built from the table. No route that controls a printer needs less than
printer-class, and no route that changes a setting less than admin-class; the
check walks the real table and is self-tested with routes built to fail it.
`crates/pop-server/tests/access.rs::no_route_needs_less_than_what_it_does`,
`crates/pop-server/tests/access.rs::the_check_fails_a_printer_route_that_needs_too_little`.
No route to start, pause, stop or resume a print exists yet; when one does,
the check covers it from its first commit.

The updater's route (`/api/updater/quiet`, #148) is for POP's own machine,
directly: not through a proxy on it, and not from the space.
`crates/pop-server/tests/access.rs::a_this_machine_route_is_for_this_machine_directly`.

**What anyone can reach, from anywhere.** Health, status, the live stream
(`/api/events`), signing in, a kiosk's check-in (which vouches for nothing
without an enrolled kiosk's credential), and the published guides.

The live stream carries printer names, job file names, error text and group
notices, and every field it carries is pinned: a new one fails the test until
someone has decided it may go out.
`crates/pop-server/tests/public_stream.rs::the_public_stream_carries_only_reviewed_fields`.
Whose print is whose is visibility-class: it goes to the public only as
`[public] owner_names` says (off, the default: nobody is named; on, first
names only), and in full to a screen signed in or local. A session cookie that
is not a session counts for nothing.
`crates/pop-server/tests/public_stream.rs::with_owner_names_off_the_public_sees_nobody_named`,
`crates/pop-server/tests/public_stream.rs::with_owner_names_on_the_public_sees_first_names_only`,
`crates/pop-server/tests/public_stream.rs::signed_in_or_at_the_space_names_are_seen_either_way`,
`crates/pop-server/tests/public_stream.rs::a_session_that_is_not_one_is_the_public`,
`crates/pop-server/tests/public_stream.rs::what_a_reconnecting_screen_missed_is_named_as_it_may_see`. Nothing public changes
anything except signing in, and that check is self-tested too.
`crates/pop-server/tests/access.rs::no_public_route_changes_anything_but_signing_in`,
`crates/pop-server/tests/access.rs::the_check_fails_a_public_route_that_writes`.

**Online, signed in.** Every route refuses whoever its need does not cover:
nobody signed in gets 401 on any route that needs an account or a class, and
a member online gets 403 on every printer and admin route.
`crates/pop-server/tests/users.rs::every_route_refuses_whoever_it_does_not_name`,
`crates/pop-server/tests/users.rs::every_admin_route_is_under_api_admin_and_nothing_else_is`.

**An admin online holds every class** (cal, #12): accounts, guides, the audit
log, printers' settings and secrets, where notices go, kiosks, and printer
control. Each admin sign-in from outside the space is recorded as such and
told to the group chat.
`crates/pop-server/tests/kiosks.rs::an_admin_signing_in_from_outside_is_told_to_the_group`,
`crates/pop-server/tests/tower.rs::which_printers_the_tower_runs_is_decided_by_an_admin_from_anywhere`,
`crates/pop-server/tests/printers.rs::an_admin_enters_a_code_from_anywhere`,
`crates/pop-server/tests/notify.rs::where_notices_go_is_set_by_an_admin_from_anywhere_and_nobody_else`.
A stolen admin password therefore reaches everything from anywhere; a second
factor for admins online is #175 (gap 18).

## Signing in

- **Passwords are stored as Argon2id hashes, never in plain text.** Session
  tokens are stored only as SHA-256 hashes.
  `crates/pop-server/tests/users.rs::the_database_holds_neither_password_nor_session_token`.
- **A wrong password and an unknown username get the same answer.**
  `crates/pop-server/tests/users.rs::a_wrong_password_and_an_unknown_user_get_the_same_answer`.
- **Failed sign-ins are limited (#135)**, per username and per client
  address, by `[sign_in] failures_per_account`, `failures_per_address` and
  `failure_window_secs` (10 and 50 in 15 minutes by default). A held sign-in
  is refused with 429 and `Retry-After` before its password is checked, so
  it costs no hash and adds no audit row. The username is counted as typed,
  account or not, so the refusal is the same for both. The client is the one
  a trusted proxy names, else the peer, so a forwarding header from anyone
  else does not get round it; an IPv6 client counts by its /64. The counts are
  kept in memory, so a restart forgets them. Card taps and providers'
  sign-ins check no password of POP's and are not limited.
  `crates/pop-server/tests/users.rs::failed_sign_ins_hold_the_username_whether_or_not_it_is_an_account`,
  `crates/pop-server/tests/users.rs::failed_sign_ins_hold_the_client_address_as_a_trusted_proxy_names_it`,
  `crates/pop-server/tests/users.rs::a_held_sign_in_is_free_once_its_failures_are_a_window_old`,
  `crates/pop-server/src/sign_in_limit.rs::tests::an_account_is_held_at_its_limit_and_free_once_the_oldest_ages_out`.
- **The session cookie** is `HttpOnly` and `SameSite=Lax`.
  `crates/pop-server/tests/users.rs::signing_in_starts_a_session_that_says_who_you_are`.
- **Sessions end:**
  - when they expire
    (`crates/pop-server/tests/users.rs::an_expired_session_signs_nobody_in`);
  - at a kiosk, when the screen is left alone for `[kiosk] idle_secs`: every
    sign-in from an enrolled kiosk's browser is a kiosk session, ended by POP
    itself, and use keeps it going
    (`crates/pop-server/tests/kiosks.rs::a_sign_in_at_a_kiosk_ends_when_the_screen_is_left_alone`,
    `crates/pop-server/tests/kiosks.rs::using_a_kiosk_session_keeps_it_going`,
    `crates/pop-server/tests/kiosks.rs::a_kiosk_session_lasts_as_configured`);
  - on sign-out
    (`crates/pop-server/tests/users.rs::signing_out_ends_the_session`);
  - when the account's password is reset
    (`crates/pop-server/tests/users.rs::a_password_reset_works_and_signs_out_whoever_knew_the_old_one`);
  - when the account is deactivated
    (`crates/pop-server/tests/users.rs::a_deactivated_account_is_signed_out_and_cannot_sign_in_until_reactivated`,
    `crates/pop-server/tests/users.rs::a_session_of_a_deactivated_account_is_refused_even_if_it_survived`).
- **The last active admin cannot be demoted or deactivated.**
  `crates/pop-server/tests/users.rs::an_admin_can_change_a_role_but_not_remove_the_last_admin`,
  `crates/pop-server/tests/users.rs::the_last_active_admin_cannot_be_deactivated_or_demoted`.
- **The first admin is made only from the command line** on POP's machine.
  `crates/pop-server/tests/cli.rs::create_admin_makes_an_admin_who_can_sign_in`.
- **Cross-site requests.** A write must be `Content-Type: application/json`,
  which a plain form on another site cannot send. Together with
  `SameSite=Lax` and no CORS, that is POP's defence against cross-site
  request forgery.
  `crates/pop-server/tests/users.rs::a_request_that_changes_something_must_be_json`.
  There are two exceptions. One is what slicers write with a key (#37): the upload
  (`POST /api/files/local`), a form, as slicers send it, and Cura's select
  after it (`POST /api/files/local/{id}`), which changes nothing. They
  answer only a personal API key in `X-Api-Key`, a header another site's
  form cannot set, and a member's cookie does not stand in for the key; no
  other route a cookie reaches takes a form.
  `crates/pop-server/tests/slicer_uploads.rs::without_its_key_an_upload_stores_nothing`,
  `crates/pop-server/tests/slicer_uploads.rs::only_a_key_route_takes_a_form`.
  The other is the browser's upload (#41, `POST /api/prints`), a cookie's
  route whose body is the file, not JSON: it must be
  `Content-Type: application/octet-stream` and name the file in
  `X-Filename`. A form can send neither, and either alone makes a browser ask
  POP first, which it never grants. It is the only such route
  (`access::FILE_BODIES`).
  `crates/pop-server/tests/prints.rs::the_browser_upload_takes_only_a_file_as_it_is`,
  `crates/pop-server/tests/prints.rs::only_the_browser_upload_takes_a_file`,
  `crates/pop-server/tests/prints.rs::a_browser_upload_needs_a_session_and_no_key_stands_in`.

## Training

Which printers a member may use, by their training (#17):
docs/integrations/training.md.

- **A member who loses training is refused at their next check**, from
  either source, in the same session.
  `crates/pop-server/tests/training.rs::on_the_desk_a_member_who_loses_training_is_refused_at_the_next_check`,
  `crates/pop-server/tests/training.rs::from_cs_s_a_member_who_loses_training_is_refused_at_the_next_check`.
- **POP keeps no member's CS:S tokens.** It asks CS:S with its own token,
  from the client-credentials grant with `training:members`, and keeps only
  that. `crates/pop-server/tests/training.rs::pop_asks_with_its_own_token_and_keeps_only_that`.
- **Training is never assumed.** A member CS:S can't be asked about, or a
  CS:S that doesn't answer, is refused, in words.
  `crates/pop-server/tests/training.rs::a_member_cs_s_cannot_be_asked_about_is_refused_in_words`.

## Secrets

| Secret | Where it lives | How it is kept |
|---|---|---|
| BAM! API token | `POP_BAM_TOKEN` (or `[bam] token`) | Never in the database or a backup |
| Secrets key | `POP_SECRETS_KEY` (or `[secrets] key`), 32 bytes | Never in the database or a backup |
| Bambu access codes | Database, `printer_secrets` | Sealed with the secrets key |
| Discord webhook URL | Database, `sealed_settings` | Sealed with the secrets key |
| go2rtc API password | `POP_GO2RTC_PASSWORD` (or `[go2rtc] password`) | Never in the database or a backup |
| Camera logins (#150) | Database, `printer_secrets` | Sealed with the secrets key; given only to go2rtc, in the address of the camera they were entered for |
| Printer logins (#29, #30): OctoPrint's API key, PrusaLink's user and password or key | Database, `printer_secrets` | Sealed with the secrets key; sent only to the address they were entered for (gap 20) |
| Camera addresses, without their password | BAM!'s `camera` field | Plain text; a password there is refused |
| Camera addresses, with their login | go2rtc's configuration file | Plain text, readable by the go2rtc user only (gap 17) |
| Passwords | Database | Argon2id hash only |
| Session tokens | Database | SHA-256 hash only |
| Sign-in providers' client secrets (#14) | `POP_SIGN_IN_<ID>_CLIENT_SECRET` (or the provider's `client_secret`) | Never in the database or a backup; never in a log |
| Personal API keys (#13) | Database, `api_keys` | SHA-256 hash only, with a short prefix to tell them apart |

**The secrets key** must be exactly 32 bytes.
`crates/pop-server/src/config.rs::tests::a_secrets_key_must_be_32_bytes`.

**Bambu access codes.**
- Sealed with ChaCha20-Poly1305 under a fresh nonce, bound to their printer.
  One sealed for one printer does not open as another's.
  `crates/pop-server/tests/printers.rs::the_code_is_kept_sealed_and_opens_with_its_key_only`.
- Without a secrets key, POP refuses to keep a code rather than storing it
  in plain text.
  `crates/pop-server/tests/printers.rs::without_a_secrets_key_pop_refuses_to_keep_the_code`.
- No API returns a code, and its audit entry does not hold it.
  `crates/pop-server/tests/printers.rs::entering_an_access_code_is_recorded_without_the_code`.

**Camera logins (#150).**
- Entered on the desk, from inside the space, and sealed like an access
  code, bound to their printer and to being a camera login: one sealed as
  a camera login does not open as an access code.
  `crates/pop-server/tests/printers.rs::a_camera_login_is_entered_kept_sealed_recorded_and_removed`.
- Bound to the camera address they were entered for (its scheme, host and
  port). Anyone who can change the address in BAM! cannot send the
  password to another machine, or to the camera without TLS: the login
  goes only to the address it was entered for, and the desk asks for it
  again.
  `crates/pop-server/tests/cameras.rs::a_login_goes_only_to_the_scheme_host_and_port_it_was_entered_for`.
- Given to go2rtc and nowhere else: not BAM!, not the desk, the audit log,
  the camera list or `/healthz`.
  `crates/pop-server/tests/cameras.rs::a_camera_login_entered_on_the_desk_reaches_go2rtc_and_nowhere_else`.
- A password in BAM!'s camera field is a problem with that field, said
  without repeating the password, and the printer does not run until it
  is taken out.
  `crates/pop-server/tests/printers.rs::a_password_in_bams_camera_address_is_a_problem_that_never_repeats_it`.
- Refused without a secrets key, from outside the space, for a printer
  with no camera address, and when it cannot be a login.
  `crates/pop-server/tests/printers.rs::a_camera_login_is_refused_when_it_cannot_be_kept_rightly`.

**Signing in through a provider (#14, docs/integrations/sign-in.md).**
- An ID token signs someone in only if it was signed by a key the provider
  publishes, for POP, from that issuer, unexpired, with the nonce POP sent.
  POP checks all of that with the token issued for this exact sign-in.
  `crates/pop-server/tests/sign_in.rs::a_token_the_provider_did_not_sign_signs_no_one_in`,
  `crates/pop-server/tests/sign_in.rs::a_token_for_another_client_from_another_issuer_or_expired_signs_no_one_in`.
  The test provider signs with the `rsa` crate, not the library POP verifies
  with.
- A return is accepted only by the browser that began the sign-in, bound by
  a cookie, and only once; PKCE (S256) binds the code to it as well.
  `crates/pop-server/tests/sign_in.rs::a_return_this_browser_did_not_begin_is_refused`.
- An account is linked to the provider's `sub`, never to an email or a
  username, so no one takes over an account by naming themselves after it.
  `crates/pop-server/tests/sign_in.rs::an_account_is_never_taken_over_by_naming_yourself_after_it`.
- The browser goes back only to POP's own screens, never to an address in
  the request.
  `crates/pop-server/tests/sign_in.rs::only_pops_own_screens_are_gone_back_to`.
- A provider's roles make admins only when configured, and take back only
  what they gave: never an admin made on the desk, never the last admin.
  `crates/pop-server/tests/sign_in.rs` (the roles tests); gap 21.
- POP's requests to the provider follow no redirects.

**Personal API keys (#13).**
- Shown once, when made, and kept only as their SHA-256: not in the
  database, the list, or the audit log. On screen they are marked so a
  feedback screenshot hides them, and the backstop catches one anywhere
  else (`pop_…`).
  `crates/pop-server/tests/api_keys.rs::a_key_is_shown_once_and_kept_only_as_a_hash`,
  `web/src/lib/phone/Keys.test.ts`, `web/src/lib/feedback/redact.test.ts`.
- Good only on routes marked for keys (`Need::Key`: what a slicer reads
  and sends as OctoPrint's, #37: the connection test, the upload, and
  what Cura's plugin reads besides, none of which reaches a printer). On every other route, a request carrying a live
  admin's key is answered exactly as the same request without it, inside
  the space and outside: a key reaches nothing local-only, controls no
  printer, changes no setting, and a session does not stand in for one.
  `crates/pop-server/tests/api_keys.rs::a_key_adds_nothing_to_any_route_but_the_slicers`.
- Refused once revoked, or while their owner's account is deactivated;
  only their owner can revoke them, and each person has at most twenty.
  `crates/pop-server/tests/api_keys.rs`.
- In a slicer's settings and on the space's network as written: the same
  exposure as an OctoPrint key (gap 20). A key can only send files and read
  its owner's prints, and its owner can revoke it at once.

**Printer logins (#29, #30).**
- Entered on the desk by an admin and sealed like a camera login, bound to
  their printer and to being a printer login: one sealed as a printer login
  does not open as a camera login, and neither shows in the audit log.
  `crates/pop-server/tests/printers.rs::a_prusalink_login_is_entered_kept_sealed_bound_recorded_and_removed`.
- Bound to the address BAM! gave the printer when the login was entered.
  Given another, POP does not sign in there with it: no API key is sent, no
  Digest answered, and the desk asks for it again.
  `crates/pop-server/tests/printer_logins.rs::a_login_is_not_given_to_an_address_it_was_not_entered_for`.
- OctoPrint takes a key only; refused without a secrets key, signed out,
  for a printer that connects some other way, and when it cannot be one.
  `crates/pop-server/tests/printers.rs::octoprint_takes_an_api_key_and_nothing_else`,
  `crates/pop-server/tests/printers.rs::a_printer_login_is_refused_when_it_cannot_be_kept_rightly`.
- Never in a log or a panic: `Login`'s Debug hides the secret.
  `crates/pop-printers/src/prusalink.rs::tests::a_login_never_shows_its_secret`.

**Automatic upgrades (#148, docs/upgrades.md).** Off unless turned on. The
updater runs as root, since it replaces POP's binary and restarts it, so
what it installs is only what both release keys signed (docs/releases.md).
- A release is used only when its ML-DSA-65 and Ed25519 signatures both
  check, the binary is the one its SHA256SUMS names, and it is newer than
  what runs; an older signed release cannot be passed off as a newer one.
  `crates/pop-release/tests/check.rs::either_signature_wrong_fails_the_release`,
  `crates/pop-release/tests/check.rs::a_release_is_only_the_version_it_signed`,
  `crates/pop-updater/tests/updater.rs::a_tampered_release_is_refused_and_not_tried_again`,
  `crates/pop-updater/tests/updater.rs::an_older_or_the_same_release_is_never_applied`.
- A release that does not come up healthy is rolled back, with the database
  as it was before it.
  `crates/pop-updater/tests/updater.rs::a_failing_release_that_migrated_gets_the_database_back`.
- The release workflow publishes nothing its committed public keys do not
  check. `tools/sign-release-check.sh` (CI's package job).
- Whether the tower is busy, and with which printers, is told to this
  machine only.
  `crates/pop-server/tests/updater.rs::the_updater_is_told_the_version_and_whether_it_is_quiet_from_this_machine_only`.
- Not covered: whoever holds the release keys' secrets, or can push a tag
  that runs the release workflow, can ship a release every updater takes.
  That is the repository's admins.

**The Discord webhook.**
- Sealed the same way, and shown again only masked.
  `crates/pop-server/tests/notify.rs::a_saved_webhook_is_sealed_and_never_shown_in_full`,
  `crates/pop-server/src/notify.rs::tests::a_saved_webhook_is_shown_without_its_token`.
- Never written to the log, and kept out of its audit entries.
  `crates/pop-server/tests/notify.rs::the_token_never_reaches_the_log`,
  `crates/pop-server/tests/notify.rs::setting_clearing_and_testing_are_recorded_without_the_url`.
- Without a key it is not kept.
  `crates/pop-server/tests/notify.rs::without_a_secrets_key_no_webhook_is_kept`.
- Only a Discord URL is accepted, and a notice can ping nobody.
  `crates/pop-server/tests/notify.rs::a_webhook_that_is_not_discords_is_refused_by_name`,
  `crates/pop-server/tests/notify.rs::a_notice_is_one_plain_sentence_that_can_ping_nobody`.

**The BAM! token** is sent on every request to BAM!, and `/healthz` reports
on BAM! without naming its address.
`crates/pop-integrations/tests/bam.rs::every_request_carries_the_token_and_asks_only_what_was_recorded`,
`crates/pop-server/tests/printers.rs::healthz_reports_bam_by_name_and_without_detail`.
- POP's one write to BAM! is adding a spool (#259), off unless an admin
  sets `[filament] add_spools`, and only by an admin. BAM! itself bounds
  it: the token holds `assets.write` in the filament's scope only, so an
  asset anywhere else is refused by BAM!, not by POP.
  `crates/pop-integrations/tests/add_spool.rs::a_category_outside_the_scope_is_refused`,
  `crates/pop-server/tests/filament.rs::only_an_admin_adds_a_spool_and_only_when_pop_may`.

**Cameras and go2rtc** (docs/integrations/go2rtc.md).
- A camera's address is never shown to admins, and never in an error POP
  makes about a request to go2rtc.
  `crates/pop-server/tests/cameras.rs::each_cameras_health_is_what_go2rtc_shows_and_admins_see_it`,
  `crates/pop-integrations/tests/go2rtc.rs::an_error_never_repeats_a_cameras_address`.
- Only `rtsp`, `rtsps`, `http` and `https` cameras are taken from BAM!; and
  go2rtc's own refusal of a source that runs a program is kept, in its words.
  `crates/pop-integrations/tests/go2rtc.rs::a_source_go2rtc_refuses_is_refused_in_its_words`.
- POP removes every `pop_` stream no printer wants, so a camera's address
  does not stay in go2rtc after its printer leaves, and leaves every other
  stream alone.
  `crates/pop-server/tests/cameras.rs::streams_that_are_not_pops_are_left_alone_and_stale_ones_of_pops_go`,
  `crates/pop-server/tests/cameras.rs::a_printer_that_leaves_the_tower_leaves_go2rtc`.
- go2rtc asks nothing of requests from its own machine unless `local_auth`
  is on, so POP checks: with a password set, it asks go2rtc once with none,
  and if go2rtc answers, it says so in the log and fails the `go2rtc` health
  check by name.
  `crates/pop-server/tests/cameras.rs::health_says_when_go2rtc_asks_for_no_password`,
  `crates/pop-integrations/tests/go2rtc.rs::whether_go2rtc_asks_for_its_password_is_seen`.
- A wrong go2rtc password is said as such on `/healthz`, and nothing goes in.
  `crates/pop-server/tests/cameras.rs::a_wrong_go2rtc_password_is_said_and_cameras_read_unknown`.
- Watching is visibility-class (#12): anyone local, signed in or not, and any
  member online; nobody else. Only a tower printer's camera: no go2rtc
  stream can be named.
  `crates/pop-server/tests/cameras.rs::only_members_watch_and_only_a_tower_printers_camera`,
  `crates/pop-server/tests/cameras.rs::the_space_watches_without_signing_in_and_outside_does_not`.
- Watching is read-only: nothing a viewer sends reaches go2rtc but a codec
  list POP has checked, and go2rtc's own words about a camera never reach the
  viewer.
  `crates/pop-server/tests/cameras.rs::a_member_watches_an_h264_camera_and_nothing_else_they_send_reaches_go2rtc`,
  `crates/pop-server/tests/cameras.rs::a_codec_list_that_is_not_one_is_refused_before_go2rtc_hears_it`,
  `crates/pop-server/tests/cameras.rs::what_go2rtc_says_about_a_camera_never_reaches_a_viewer`.
- A Bambu printer's own camera is reached with its certificate pinned, as
  its MQTT is: go2rtc, which would check none, gets the RTSPS camera only
  through POP's relay, and a different certificate stops the relay.
  `crates/pop-server/tests/bambu_cameras.rs::an_x1s_camera_is_played_by_go2rtc_through_the_pinned_relay`,
  `crates/pop-server/tests/bambu_cameras.rs::an_x1_with_another_certificate_gets_nothing_and_admins_are_told_why`,
  `crates/pop-printers/tests/bambu_camera.rs::the_relay_passes_nothing_to_a_camera_with_another_certificate`.
- The port-6000 camera stream is read by a decoder fuzzed to never panic or
  hold more than one picture.
  `crates/pop-printers/tests/bambu_camera.rs::the_decoder_survives_whatever_a_camera_sends`.
- No more than 16 watch at once.
  `crates/pop-server/tests/cameras.rs::no_more_than_the_limit_watch_at_once`.

**Backups** hold the database, so they include the sealed secrets and the
hashes, but never the secrets key or the BAM! token. A backup alone opens
none of the sealed secrets. Restoring refuses an archive that has been
altered or that would write outside the data directory.
`crates/pop-server/tests/backup.rs::an_altered_file_is_refused_by_name`,
`crates/pop-server/tests/backup.rs::a_path_that_leaves_the_data_directory_is_refused_before_it_is_written`,
`crates/pop-server/tests/backup.rs::a_restore_never_overwrites_a_database`.

## Printers

**Bambu printers** speak TLS with a self-signed certificate. POP pins each
printer's certificate the first time it connects. If the certificate later
changes, POP refuses the connection, shows the printer as not just offline
but changed, and never sends the access code to the new certificate.
`crates/pop-printers/tests/bambu.rs::the_certificate_is_pinned_on_first_contact`,
`crates/pop-printers/tests/bambu.rs::a_different_certificate_is_refused_and_shown_not_just_offline`,
`crates/pop-printers/tests/bambu.rs::pins_are_kept_per_printer`,
`crates/pop-server/tests/run.rs::a_bambu_pin_outlives_a_restart`.

## The kiosk

Anyone in the space can touch the kiosk, so it is treated as public.
- It shows what `/api/events` and the published guides show anyone, and
  calls nothing else.
- It never resumes a print.
  `web/src/lib/tower/HandView.test.ts › "never offers to resume a print that stopped"`.
- Its "needs a hand" view returns to the printers after two minutes
  untouched, but not while someone is using it.
  `web/src/lib/tower/HandView.test.ts › "goes back when asked, and when left alone"`,
  `web/src/lib/tower/HandView.test.ts › "is not sent back while someone is using it"`.
- **A card tap signs in only at the kiosk whose reader it was** (#18, #19),
  and a tap at a reader no kiosk has signs in nowhere.
  `crates/pop-server/tests/card_sign_in.rs::a_tap_is_for_its_own_kiosk_and_for_no_other`.
- **Only a lease the edge sealed for POP signs anyone in** (#18). One that
  is unsigned, sealed with another key, or a copy of one already had, signs
  nobody in, on the broker as in POP's own code.
  `crates/pop-integrations/src/css_device.rs::tests::an_unsigned_or_wrongly_sealed_or_replayed_lease_signs_nobody_in`,
  `crates/pop-integrations/tests/css_device.rs::an_unsigned_lease_on_the_broker_is_no_tap`,
  `crates/pop-server/tests/card_sign_in.rs::a_sealed_lease_on_the_broker_reaches_its_kiosk_and_a_forged_one_does_not`.
- **The tap's routes answer only an enrolled kiosk's credential**, and a
  session, even an admin's, is not one.
  `crates/pop-server/tests/users.rs::every_route_refuses_whoever_it_does_not_name`.
- **A card sign-in never makes or takes away an admin.** A lease names no
  roles; only a browser sign-in's ID token does.
  `crates/pop-server/tests/card_sign_in.rs::a_card_sign_in_never_makes_or_unmakes_an_admin`.
- **POP's command key is kept sealed**, with its other secrets, and never
  shown.
  `crates/pop-server/tests/card_sign_in.rs::pops_identity_is_kept_sealed_and_never_replaced`,
  `crates/pop-server/src/css_device.rs::tests::the_token_and_key_are_never_shown`.

## Guides

- **Only an admin writes or reads drafts.** A stranger finds no draft, and
  no draft's image.
  `crates/pop-server/tests/guides.rs::only_an_admin_writes_or_reads_drafts`,
  `crates/pop-server/tests/public_guides.rs::a_stranger_reads_a_published_guide_and_finds_no_draft_or_its_image`,
  `crates/pop-server/tests/public_guides.rs::the_public_list_has_only_published_guides`,
  `crates/pop-server/tests/error_guides.rs::a_link_to_a_draft_is_never_shown_to_anyone`.
- **A public guide cannot be changed through its public address.**
  `crates/pop-server/tests/public_guides.rs::a_public_guide_cannot_be_changed_through_its_public_address`.
- **Images are PNG, JPEG or WebP, checked by their bytes, not their name.**
  SVG and HTML are refused, and images are served with `nosniff`.
  `crates/pop-server/tests/guides.rs::an_image_that_is_not_one_is_refused`,
  `crates/pop-server/tests/guides.rs::an_image_is_kept_beside_the_print_files_and_a_step_may_use_it`.
- **Search engines index nothing**, unless the space allows its public
  guides to be indexed.
  `crates/pop-server/tests/server.rs::no_screen_is_indexed_but_the_public_guides_when_allowed`,
  `crates/pop-server/tests/public_guides.rs::the_license_is_shown_and_indexing_is_off_unless_allowed`.

## Prints waiting to be sent

- **A member sees, and deletes, only their own prints; an admin, everyone's.**
  Someone else's print, and its picture, are not found, with the same
  answer as a print that does not exist.
  `crates/pop-server/tests/prints.rs::a_member_sees_and_deletes_only_their_own`.
- **A print's file is named by a random id, never by its upload's name**,
  which is kept only to show, its last path part alone, so an uploaded name
  cannot reach outside `files/prints/`.
  `crates/pop-server/src/prints.rs::tests::a_name_is_its_last_part_and_says_what_it_is`,
  `crates/pop-server/tests/prints.rs::a_print_is_kept_whole_with_what_its_slicer_wrote`.
- **An upload is refused as soon as it passes the size limit**, and leaves
  nothing behind, whole or cut short.
  `crates/pop-server/tests/slicer_uploads.rs::a_print_past_the_limit_is_refused_as_it_arrives_and_leaves_nothing`,
  `crates/pop-server/tests/slicer_uploads.rs::an_upload_cut_short_leaves_nothing`.
- **A member's waiting prints are limited in size, number and total**, and
  two uploads at once cannot both take the last place.
  `crates/pop-server/tests/prints.rs::a_member_may_have_so_many_waiting_and_so_much`,
  `crates/pop-server/tests/prints.rs::two_uploads_at_once_cannot_both_take_the_last_place`.
- **An archive cannot make POP decompress more than it allows.** Each size
  is checked before decompressing, and an entry that grows past what it
  says is refused one byte past it.
  `crates/pop-gcode/tests/threemf.rs::a_zip_bomb_is_refused_when_it_says_too_much_and_when_it_lies`,
  `crates/pop-gcode/tests/threemf.rs::the_gcode_limit_is_for_all_plates_together`,
  `crates/pop-gcode/tests/threemf.rs::the_reader_survives_whatever_an_archive_holds`.
- **What a slicer wrote is its uploader's claim.** The printer model,
  material and grams are read from comments anyone can write. They choose
  what to offer and say what a print needs; nothing trusts them further.
- **A print waiting too long is deleted, and its owner told.**
  `crates/pop-server/tests/prints.rs::a_print_waiting_too_long_is_deleted_and_its_owner_told`.

## The audit log

Only an admin reads it. Every route that changes something is listed in
`crates/pop-server/tests/audit.rs`, and the list must equal the route table.
`crates/pop-server/tests/audit.rs::every_write_route_is_in_this_file`.

Each route has its own test that it is recorded, for example:
- `crates/pop-server/tests/audit.rs::a_failed_sign_in_is_recorded_without_the_password`
- `crates/pop-server/tests/tower.rs::adding_and_declining_are_recorded`
- `crates/pop-server/tests/guides.rs::writing_editing_publishing_and_renaming_are_recorded`

## Remote access

docs/remote-access.md puts POP behind a proxy for watching from outside
(#93). Its example, docs/remote/nginx.conf, forwards every route POP allows
from anywhere and no route kept to the space, refuses API paths POP does not
have, and sets the forwarding header rather than adding to one a client
sent. `crates/pop-server/tests/remote_access.rs::the_example_forwards_what_pop_allows_from_anywhere_and_nothing_else`,
`crates/pop-server/tests/remote_access.rs::the_check_fails_an_example_that_forwards_too_much_or_forges_nothing`.
The test reads the file as nginx chooses locations; nginx itself is not run
in POP's tests. POP's own refusal of local-only routes from outside does not
depend on the proxy.

## Flagging a problem

A member watching can flag that something looks wrong (#63), and POP tells
the group chat (docs/integrations/discord.md). It never touches the printer:
the printer is asked nothing new.
`crates/pop-server/tests/report.rs::a_report_never_touches_the_printer`.
Only members signed in can flag, a limited number of times an hour, and a
printer is not posted about again for ten minutes; what they write is posted
as plain text that can ping nobody.
`crates/pop-server/tests/report.rs::only_members_flag_and_only_a_printer_on_the_tower`,
`crates/pop-server/tests/report.rs::a_printer_flagged_a_moment_ago_is_not_posted_about_again`,
`crates/pop-server/tests/report.rs::what_a_member_writes_is_posted_as_plain_text`.

## Feedback

Feedback is filed as issues on a public repository (#96,
docs/integrations/github-feedback.md), so what a report carries is public.

- Only roles named in `[feedback] roles` (admins, by default) may file it.
  `crates/pop-server/tests/feedback.rs::only_those_holding_feedback_file_can_file_and_see_the_button`.
- The context is scrubbed on the server of tokens, cookies, `Authorization`
  values and query strings, each kind caught on its own; the printers'
  states in it name nobody.
  `crates/pop-server/tests/feedback.rs::no_token_cookie_or_authorization_reaches_the_issue`,
  `crates/pop-server/tests/feedback.rs::each_kind_of_token_is_caught_by_itself`.
- The screenshot is a PNG with its metadata taken out.
  `crates/pop-server/tests/feedback.rs::metadata_goes_and_the_picture_stays`.
- The GitHub App's private key stays on the server; the browser never sees
  it. A report names who filed it, by name, as the issue says it will.

- The screenshot is redacted before it becomes an image, on a clone of the
  page: what screens mark with `use:sensitive` (members' names, usernames,
  job file names, notices naming owners) becomes a labelled block; form
  fields are emptied; camera pictures become grey boxes; and a backstop
  takes emails, long numbers, UUIDs and tokens out of every text left, each
  kind caught on its own. The page on screen is untouched.
  `web/src/lib/feedback/redact.test.ts › "leaves nothing marked in the clone, and the page as it was"`,
  `web/src/lib/feedback/redact.test.ts › "catches what was not marked: an email, a card number, a token"`,
  `web/src/lib/feedback/redact.test.ts › "catches each kind of secret by itself"`.
- No screen renders a member's details outside `use:sensitive`, so a new
  one cannot forget to; the check is fed a screen that forgot.
  `web/src/lib/feedback/structure.test.ts › "are always inside use:sensitive"`,
  `web/src/lib/feedback/structure.test.ts › "fails a screen that renders a name unmarked"`.
  It sees member details by how templates reach them; one reached through
  a variable named for something else is not seen, and the backstop and the
  person looking at the picture before sending stand behind that.

## Gaps

Each of these is true of POP today, or untested, and none is claimed above.

**Reach.**
1. **Superseded (#12).** This gap asked that the kiosk alone, and not any
   other device on the space's network, could use the space's routes (#131).
   cal decided otherwise on #12: a device on the space's network holds the
   same classes as the kiosk, and a network counts only while an enrolled
   kiosk vouches for it. See "Classes, local and online".
2. **Closed (#12).** POP's own machine was local by its address, tunnels
   included (#132); now nothing is local without a kiosk's check-in from its
   network. `crates/pop-server/src/access.rs::tests::this_machine_is_not_the_space_by_itself`.
3. **Closed (#12).** The settings routes had no test that failed if they
   were opened up (#133); now every route that changes a setting must need
   admin-class, which the table check enforces and its self-test proves.
   `crates/pop-server/tests/access.rs::the_check_fails_a_printer_route_that_needs_too_little`.
4. **Closed (#134).** The live stream's fields are pinned, and owners'
   names on it follow `[public] owner_names`; see "What anyone can reach".

**Signing in.**
5. **Closed (#135).** Failed sign-ins are limited per username and per
   client address; see "Signing in".
   `crates/pop-server/tests/users.rs::failed_sign_ins_hold_the_username_whether_or_not_it_is_an_account`.
6. **The session cookie is not `Secure` (#93), and lasts 30 days.** Expired
   sessions are never deleted. (A sign-in at an enrolled kiosk now ends left
   alone, #12; one on a kiosk that is not enrolled is an ordinary session.)
   Tracked in #136.
7. **The Argon2 parameters are the library's defaults**, and untested.
   **Equal timing** for unknown, deactivated and wrong-password sign-ins is
   intended, and untested. Tracked in #137.
8. **POP sends no `Content-Security-Policy`, frame or HSTS headers.** Guide
   text is plain text that the screens escape, but no test says so. Tracked in #138.

**Secrets and data.**
9. **The data directory, database and backups are written with default
   file permissions.** Tracked in #139.
10. **POP's configuration derives `Debug` with the BAM! token, the go2rtc
    password and the secrets key in it.** Nothing prints it today, but nothing stops it. No test
    keeps the BAM! token, cookies or request headers out of the log. Tracked in #140.
11. **A sealed setting (the webhook) is not tested against being moved to
    another setting's row**, as access codes are. Tracked in #141.

**Printers, the audit log and uploads.**
12. **There is no way yet to accept a Bambu printer's legitimately changed
    certificate.** `docs/printers/bambu.md` says an admin confirms it. Tracked in #142.
13. **TLS verification to BAM! and Discord is the library default, and
    untested.** BAM! may be configured over plain `http`. Moonraker defaults
    to plain `ws`. Tracked in #143.
14. **Some changes are not recorded in the same transaction as their audit
    entry:** access codes, the webhook, guides and error-guide links. If
    the audit write fails, the change stands without its entry. Tracked in #144.
15. **A guide image's 5 MB limit is likely unreachable**, because the
    server's default request size is 2 MB. Tracked in #145.

**Cameras.**
16. **Closed (#149).** POP checks that go2rtc asks for its password: see
    "Cameras and go2rtc".
17. **Camera logins are plain text in go2rtc's configuration file.**
    go2rtc needs them to play the cameras, and keeps every stream POP gives
    it in that file, with its login; a Bambu X1's access code is among them,
    in go2rtc's address for POP's relay. The BAM! half is closed (#150):
    logins are entered and sealed in POP, and BAM! holds addresses only.
    POP does not set the file's permissions; docs/deployment.md installs
    it `0600`, owned by the go2rtc user, and go2rtc's unit runs with
    `UMask=0077`.

**Admins and kiosks (#12).**
18. **An admin online needs only a password.** An admin signed in from
    outside the space holds every class, so a stolen admin password reaches
    everything from anywhere. Each such sign-in is told to the group chat, so
    it is seen, but nothing refuses it. A second factor is #175.
19. **A kiosk's credential vouches wherever it is used.** It is a cookie, and
    on a space network served over plain HTTP it crosses the network in the
    clear. Copied to another device, it makes that device's network the
    space's: harmless on the kiosk's own network, which is already local, but
    it would make another configured network local too. Serve POP over HTTPS
    at the space (docs/remote-access.md), configure only the networks that
    are the space, and revoke a kiosk you suspect on the desk.
20. **An OctoPrint API key crosses the space's network as written.** POP
    talks to OctoPrint and PrusaLink over the address BAM! gives, which on
    a printer's own network is usually plain HTTP. PrusaLink on the printer
    uses HTTP Digest, which never sends its password; an API key (OctoPrint,
    or PrusaLink on a Raspberry Pi) is in every request, readable by anyone
    who can watch that network. Give the printer an `https://` address where
    its host offers one, keep printers on a network members' devices do not
    share, and use a key that can only watch and print, not administer.

21. **A provider's role taken away reaches POP only at the next sign-in.**
    POP reads a provider's roles from the ID token at sign-in. Someone made
    an admin by `admin_roles` stays one, with any session they hold, until
    they next sign in through that provider. Remove them on the desk too when
    it matters at once.
22. **POP's OpenID Connect library depends on the `rsa` crate**, which has a
    published timing weakness (RUSTSEC-2023-0071) in operations with a
    private key. POP only verifies signatures with it, using the provider's
    public key, which that weakness does not touch.

**Card sign-in (#18).**
23. **POP believes CS:S's edge about who tapped, and where.** A lease is
    sealed with POP's command key, which CS:S hands the edge so that it can
    seal for POP. Whoever holds the edge, or CS:S, can sign any member in at
    any kiosk. Whoever can only publish on the space's broker can sign nobody
    in, and can only stop POP hearing the edge. Keep the edge's machine as
    you keep CS:S's, and give the broker logins
    (docs/integrations/card-sign-in.md).

**Training.**
24. **POP's own CS:S token reads every member's training.** That is what
    `training:members` is for, and why POP keeps no member's tokens; but
    whoever reads POP's client secret, in `/etc/pop/pop.env`, can read every
    member's training too. Grant the scope to POP alone.
25. **Nothing runs a printer yet, so nothing calls the check but its own
    route** (`GET /api/printers/{bam_id}/training`). Each printer action, as
    it comes, must call `training::may_use` before acting, and test it.
