# Checks

Before a print is sent to a printer (#45), POP checks it (#43). Each check
is set on the desk's **Checks**:

- **Off:** not asked.
- **Warn:** the member is told why, and may carry on. Carrying on is
  recorded in the audit log, with what each warning said.
- **Block:** the print is not sent.

Each check has a setting for the whole tower, and an admin can set it
otherwise for one printer: that printer's own setting wins, until it is set
back to the tower's. Every result names its check and says why in words for
the member, passed or not, so the kiosk shows the whole list.

| Check | Asks | Until set otherwise |
| --- | --- | --- |
| Training | Is the member trained on this printer? (#17) | block |
| Bed cleared | Is the last print off the bed? (#36) | block |
| Printer model | Was the file sliced for this printer? (#24) | warn |
| Material | Does the printer take the print's filament? | warn |
| Filament | Does the shelf have enough of the print's filament? (#78) | warn |

Training and a cleared bed block until set otherwise: one is the space's
rule, the other a print on top of a print. A member may know better than the
file what printer and filament it suits, so those warn. So does the shelf,
which is as last weighed: BAM! itself refuses a spool more than it has when
the print is sent.

## What each asks (#44)

- **Training:** as docs/integrations/training.md says, from POP's desk or
  from CS:S. A printer that names no training needs none.
- **Bed cleared:** whether a print is still on the printer's bed
  (docs/printers/README.md), naming whose it is.
- **Printer model:** whether the plate was sliced for the printer's model in
  BAM!, or one an admin joined to it (docs/integrations/bam.md).
- **Material:** whether the printer's materials in BAM! include every
  filament the plate uses, compared without regard to case.
- **Filament:** whether the shelf, as every screen shows it, has what the
  plate needs of each material: each filament's grams, or the plate's total
  under its one material, rounded up (docs/integrations/bam.md). A file that
  doesn't say which material is compared with everything on the shelf.

A check that cannot tell passes, and says so: a file that does not say what
printer or filament it was sliced for, or how much it uses; a printer BAM!
says nothing of; or a POP that reads no filament. A
warning on every such print would teach members to ignore warnings; put the
model and materials in BAM! instead.

`GET /api/prints/{id}/printers/{bam_id}/checks` gives every check for sending
a print, or its plate `?plate=`, to a printer on the tower: the print's
owner's, from anywhere, to see before going to the tower.

