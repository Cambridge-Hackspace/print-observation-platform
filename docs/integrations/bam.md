# BAM!

POP reads its printers from BAM! (ADR 0001): a category of BAM! assets, and
the fields that say how to reach each printer. It reads the filament from
BAM! too ([below](#filament)). It never writes a printer to BAM!, and keeps
no inventory of its own; the one thing it may add is a spool of filament,
where an admin lets it ([below](#adding-spools)). This was built against BAM! v0.20.0, and the
filament against v0.20.1.

## Giving POP a token

POP needs an API token that can read the printer category's assets and
events, and nothing more. In BAM!, a token holds roles, so:

1. **Make a role** that holds `assets.read` and `events.read` (Settings →
   Roles), named for POP. Where POP reads the filament, it holds
   `stock.record` too: POP takes what a print uses from its spool
   ([below](#using-filament-when-a-print-is-sent)). To let POP add
   spools, it holds `assets.write` in the filament's scope only
   ([below](#adding-spools)).
2. **Narrow it to the printers and filament** (recommended). BAM! limits
   what a role reaches with *scopes*, which are labels on categories: put a
   scope (say `pop`) on the printer category and the filament category,
   which their subcategories inherit, and give the token the POP role in
   that scope only. Without this, the token can read every asset in BAM!.
3. **Make an API token** with that role, and give its secret to POP. BAM!
   shows the secret once.

A token that is wrong, expired or revoked shows on POP's health check as
"BAM! refused POP's token"; one whose role lacks a permission says which.

## The printer category

POP reads the assets **directly in** the category you name. Assets in its
subcategories are not printers to POP, and neither are archived ones, which
POP retires (#23). Which of the category's fields give each printer's
connection, address, camera, model, materials and training is set in POP
(#21).

## Which fields say what

The `[bam.fields]` section of POP's configuration names, by key, the field
of the printer category that gives each printer's settings
(`pop.example.toml` has the defaults):

| Setting | Default key | What POP needs in it |
| --- | --- | --- |
| connection | `connection` | `moonraker`, `octoprint`, `prusalink`, `bambu` or `usb_serial` |
| address | `address` | Moonraker: its host, or a ws:// or http:// address. OctoPrint and PrusaLink: an http:// or https:// address; their login is entered on POP's desk (docs/printers/octoprint.md, docs/printers/prusalink.md). Bambu: its IP address or name alone. USB: the device, such as /dev/ttyACM0, with its baud after an @ if it isn't 115200 (docs/printers/usb.md) |
| camera | `camera` | an rtsp, rtsps, http or https address, without its password, or `built-in` for a Bambu printer's own camera (optional; docs/printers/bambu.md). A camera's login is entered on POP's desk |
| model | `model` | the model, as people say it (optional). A print is offered the printers whose model its slicer wrote into it: see below |
| materials | `materials` | the materials it prints, comma-separated (optional) |
| training | `training` | the training level it needs, where training is ticked on POP's desk (optional) |
| css_tool | `css_tool` | the CS:S tool whose training it needs, by its id or external id, where training comes from CS:S (optional; docs/integrations/training.md) |
| serial | `serial` | a Bambu printer's serial number |

A printer whose fields are missing or wrong is not run: POP's admin list
(`GET /api/admin/printers`) shows it with each problem, naming the field, so
it can be put right in BAM!.

## Which printers a print fits

A slicer writes the printer model it sliced for into the file, and POP
offers a print the printers on the tower of that model (#24). Slicers name
the same printer differently (PrusaSlicer "MK4S", SuperSlicer "ENDER3V2",
OrcaSlicer "Creality Ender-3 V2", Bambu Studio "Bambu Lab A1 mini"), so POP
compares letters and digits only, in any case, with a maker's name in front
taken off. "Ender-3 V2" in BAM! fits all three of SuperSlicer's, OrcaSlicer's
and its own spelling; it does not fit a file for the "Ender-3", nor an MK4
one for the "MK4S".

What that does not join, an admin can, on the desk's **Printer models**: an
alias says a file sliced for one model runs on printers of another. The desk
lists the models waiting prints were sliced for that no printer on the tower
fits, to show which aliases are wanted. A printer with no model in BAM! fits
no print by its model; what the kiosk does with a print that fits no printer,
or names none, is the checks' to say (#43, #44).

## Secrets stay in POP

A Bambu printer's LAN access code never goes in BAM!. An admin enters it in
POP, at the space (it changes a printer's settings), and POP keeps it sealed
with ChaCha20-Poly1305 under the key in `POP_SECRETS_KEY` (`openssl rand
-base64 32`). Without a key, POP refuses to keep it, rather than keep it in
plain text. Changing the key means entering the codes again.

## Keeping up with BAM!

POP keeps BAM!'s live connection open (`/api/v1/events/live`), filtered to
the printer category's created, edited, archived and restored events, and
reads the category again on each. BAM! does not replay what a connection
missed, so POP reads the whole category every time it connects, and every
five minutes besides. While the live connection is down, POP's printers are
as BAM! last said, and `/healthz` says so (`bam_live`). The filament has its
own connection, filtered to its category's events and each spool's weight
and running-low flag changing, and its own check (`bam_filament_live`). The
token needs `events.read` for this, and BAM! allows five live connections
per token.

## Filament

POP shows what filament is on the shelf from BAM! (#76), and keeps no stock
of its own. Set it up in BAM! as BAM!'s own "Stock and lending" page
describes:

1. **A filament category** that is consumable and weighs in grams: unit
   `g`. Subcategories under it, such as one per material, are read too, so
   long as each weighs in `g` as well (BAM! adds up a category's spools only
   where the units match).
2. **Fields** on the filament category, which its subcategories inherit:
   - `material`: what a slicer's file names it, `PLA` or `PETG` (a select
     keeps it spelled one way);
   - `color`: `Black`, `Coral`;
   - `brand`;
   - `bought`: `space` for bought by the space, `communal` for bought
     together;
   - `swatch`: its color as `#RRGGBB`, which the tower and phones draw its
     spool in. Anything else in it is ignored, and the spool is drawn plain;
   - `tare`: what the spool weighs empty, in whole grams (`250`, or
     `250 g`), so a spool weighed back in on its reel is taken as its
     filament.

   Each is optional on a spool. Different keys are set in POP's
   `[filament.fields]`.
3. **Each spool is an asset** whose stock is counted by quantity, in `g`: a
   new 1 kg spool is 1000. A threshold on a spool, or on a category, makes
   BAM! flag it running low, and POP shows BAM!'s flag as it is. BAM! holds a
   spool's flag off while its category still holds enough in total (its
   "quiet bins"), so a nearly empty spool is not running low while another
   of the same is full.

Then set `[filament] category` to the filament category's id. POP reads it
with the same token as the printers, and keeps up with it the same way
([below](#keeping-up-with-bam)), on its own live connection, which also
carries each spool's weight changing. Anything in the category that is not
weighed in grams, such as a spool holder, is listed as not filament POP can
weigh, and archived spools are left out.

`GET /api/filament` gives the spools, to anyone at the space and to members
online, as the tower's printers are.

The tower's **Filament** button and the phone's Printers tab show the shelf
(#77): each material in each color, its spools added up, with BAM!'s
running-low flag and who paid. Every screen is sent it on the live stream,
and told when it changes. That stock names no spool, so it goes out on the
public stream as the printers do; the spools themselves stay with
`GET /api/filament`.

Colors the shelf doesn't have, members ask for in POP (docs/requests.md).

## Using filament when a print is sent

Where POP reads the filament, sending a print at the kiosk asks which spool
is on the printer (#78), offering the spools of the print's material, with
the one the last print there used chosen already. POP takes what the
slicer says the print uses, rounded up to the gram, from that spool in BAM!
(`POST /api/v1/assets/{id}/quantity` with a negative `adjust`) **before** it
starts the printer:

- BAM! takes it under its inventory lock, so two prints sent at once can't
  both take a spool's last.
- A spool without that much is refused by BAM!, and so is the print, saying
  how much is left. Nothing is sent.
- A printer that refuses the print gets it given back.
- A BAM! that can't be asked (down, or a token without `stock.record`)
  doesn't stop the print: the use is owed, and POP takes it once BAM! will,
  checking every minute. If the spool has less than is owed by then, the
  print used what was left, and the spool is set to 0.

When the spool hasn't enough, the kiosk says so (#54): what the print needs
and what the spool has, and three ways on. Another spool with enough (of
the print's material, its own color first, then the fullest), another
color from every spool, or chipping in for more: asking the space for that
color, or backing the request if someone has (docs/requests.md), with the
space's wishlist to chip in on.

The **Filament** check (#78) compares what the print needs of each material
with what the shelf has of it, as it is shown. It warns by default, since
the shelf is as last weighed. Weighing a spool back in corrects the
difference between what slicers estimate and what prints use (#79).

## Weighing a spool back in

When a spool goes back on the shelf, it is weighed (#79): at the tower,
**Filament → Weigh a spool back in**, signed in as a member, or by an admin
from anywhere (`POST /api/filament/{spool}/weigh`, `{"grams": n,
"with_spool": true|false}`). POP sets the spool's quantity in BAM! to what
the scale says (`{"set": n}`), less the empty spool's `tare` when it was
weighed on its reel, which corrects the difference between what slicers
estimate and what prints used. The spool is then on no printer, and the
weighing is in the audit log. A spool weighed on its reel whose `tare`
BAM! doesn't give is refused rather than guessed at: weigh the filament
alone, or put the empty spool's weight in BAM!.

## Adding spools

When a request comes (docs/requests.md), an admin can mark it received as
**a new spool** that POP adds to BAM! itself (#259), rather than adding it
in BAM! first and choosing it. The desk fills in the request's material and
color; the admin types the spool's name in BAM!, the grams on it, and its
brand, swatch and empty weight where they know them. A request's spool is
`communal`. The same form adds a spool that came without a request, such
as the space's own black PLA, as `space` or `communal`.

POP adds it with `POST /api/v1/assets`: in the filament category's own
subcategory named for its material (matched without regard to case), or
in the filament category itself when there is none; with the fields
`[filament.fields]` names; and with its stock in `g`. The spool and the
request are in the audit log, and the request's backers are told as for
any spool. POP edits and archives no spool: BAM! stays where a spool's
details are kept.

It is off until an admin turns it on, because POP can't ask BAM! what its
token may do (BAM! answers a token's `GET /api/v1/auth/me` with 403):

1. **Put the filament category in a scope of its own** (say `filament`),
   as [Giving POP a token](#giving-pop-a-token) describes.
2. **Give POP's role `filament:assets.write`**: `assets.write` in that
   scope only. BAM! wants `assets.write` in the scopes of every category
   an asset goes in, so POP can add a spool to the filament and nothing
   else. Without the scope, BAM! refuses ("you cannot put assets in
   default"), and POP says so.
3. **Set `[filament] add_spools = true`.**

While it is off, the desk offers only the spools already in BAM!, and says
how to turn it on. A spool BAM! refuses (a token without the permission,
a field the category requires left out) is refused in BAM!'s words, and
the request stays as it was. Where the filament category uses BAM!'s
review states, a spool POP adds starts as a draft.

## What POP was tested against

`crates/pop-integrations/tests/recordings` holds a real BAM! v0.20.0's
answers to everything POP asks of the printers, recorded with
`tools/bam/record.py`, and a real BAM! v0.20.1's to what it asks of the
filament, recorded with `tools/bam/record_filament.py`, and to adding a
spool, recorded with `tools/bam/record_add_spool.py`. POP's tests run
against a fake that serves them. A new BAM! version is recorded the same
way.
