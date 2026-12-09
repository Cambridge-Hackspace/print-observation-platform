# Recorded BAM! answers

`v0.20.0/recordings.json` holds a real BAM!'s answers to everything POP's BAM!
client asks (#20), recorded by `tools/bam/record.py` on 2026-11-16 from BAM!
v0.20.0's own release binary (`bam-freebsd-amd64`, SHA-256
`3127f95ad6a4d97ca07b09fecb4ffb1b9bd41eccf740b91d928303b7d6c1831e`) on a fresh
database. The fake BAM! (`src/fakes/bam.rs`) serves them, and POP's tests run
against it.

The recording seeds what a space would have: printer fields (connection,
address, camera, model, materials, training, serial number), a Printers
category with a Resin printers subcategory and an unrelated Filament one, four
printers (one with no connection set), one archived, and an edit and an
archive afterwards so the event history has both. POP's token is a role with
only `assets.read` and `events.read`; its secret is never written down.

What it shows about BAM!, and what POP relies on:

- The printer list holds only the Printers category itself: Form 3, in the
  subcategory, is not in it. Archived printers are not in it either; the
  `archived=true` read holds only them.
- The event history filtered to Printers *does* include the subcategory's
  (Form 3's creation), so an event naming a category does not make its asset
  a printer.
- A bad token, no token, a missing asset and a plain request for the live
  WebSocket each have BAM!'s own refusal.
- The live WebSocket (`live`), opened as POP's sync opens it: BAM!'s hello,
  then an edit and a restore made while it was open, frame by frame. The fake
  makes its frames from these, and from the event history's, so every frame
  it sends is a shape BAM! sent.

The fake keeps the printer category's assets as state, seeded from the
recording, so a test can change a printer and see POP follow. Each request is
recorded once: the fake refuses a recording that answers one request twice.

## The filament

`v0.20.1/filament.json` holds a real BAM! v0.20.1's answers to what POP asks
about filament (#76), recorded by `tools/bam/record_filament.py` on
2026-12-02 from BAM! v0.20.1's release binary (`bam-freebsd-amd64`, SHA-256
`ae652ab99798d05d6def7ac74f7469714e89891bd551dce797ff264c1c067f91`) on a
fresh database. It seeds a Filament category weighed in grams, with PLA and
PETG subcategories and a Silk subcategory under PLA; spools in each and in the category itself; one archived;
one weighed in metres; and a spool holder with no stock; then an edit and
two uses, so the event history has them. POP's token is a role with
`assets.read`, `events.read` and `stock.record`.

What it shows about BAM!, and what POP relies on:

- An asset counted by quantity has `stock` (`quantity`, `unit`,
  `low_stock_threshold`, `is_running_low`); anything else has `null`.
- A category's list holds only its own spools, so POP reads the tree.
- Using some (`{"adjust": -50}`), using more than there is (`409`, "not
  enough stock: 680 left"), setting a weight (`{"set": 655}`), asking for
  neither (`400`), and a token without `stock.record` (`403`).
- The live WebSocket, filtered to the filament kinds, while a spool is used
  below its threshold and weighed back in. One change sends several frames:
  the weight's, then each running-low or restocked flag it moved. And BAM!
  holds a spool's flag off while its pool, the PLA category, holds enough
  ("quiet bins"): PLA Black 2 went below its threshold before the
  connection opened, but ran low only when PLA Black 1's use took PLA's
  total under PLA's threshold, in the same change.

The fake keeps every listed category's assets as state, and lists each
category's own, as BAM! does.

## Adding a spool

`v0.20.1/add_spool.json` holds a real BAM! v0.20.1's answers to POP adding a
spool of filament (#259), recorded by `tools/bam/record_add_spool.py` on
2026-12-08 from the same release binary as the filament, on a fresh
database. It seeds a Filament category with a PLA subcategory, the
filament fields (the material required), and a Tools category elsewhere;
puts the filament category in a scope of its own, `filament`; and makes
POP's token a role with `assets.read`, `events.read`, `stock.record` and
`filament:assets.write`.

What it shows about BAM!, and what POP relies on:

- `POST /api/v1/assets` with a name, a category, field values and stock
  in grams answers `201` with the asset, as a read of it would show it.
- A token without `assets.write` is refused `403`, "Forbidden: insufficient
  permissions"; one with it, putting an asset in a category outside its
  scope, is refused `403` too, "Forbidden: you cannot put assets in
  default", naming the scope.
- A required field left out is refused `400`: `required field "Material"
  (material) is missing`.
- The new spool is in its category's list, and the event history has its
  creation, then its stock.

A token cannot ask BAM! what it may do: `GET /api/v1/auth/me` answers a
token `403`, "This needs a person". So POP is told by `[filament]
add_spools`.

The fake makes new assets from the recorded one when a test lets it
(`FakeBam::let_add`), and refuses as BAM! did otherwise.

## Recording again

For a new BAM! version, on a fresh, empty BAM! listening on 127.0.0.1:18090:

```sh
bam init --config c.toml       # then set [server] host and port
bam migrate --config c.toml
bam admin create --config c.toml --email ada@example.org --password '...'
bam admin mfa require --config c.toml --role admin --off
bam serve --config c.toml &
BAM_VERSION=v0.21.0 python3 tools/bam/record.py http://127.0.0.1:18090 ada@example.org '...'
```

Then point the tests at the new version's recording and see what changed.
The filament is recorded the same way, on another fresh BAM!, with
`tools/bam/record_filament.py`.
