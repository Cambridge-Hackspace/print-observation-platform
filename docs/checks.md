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

Training and a cleared bed block until set otherwise: one is the space's
rule, the other a print on top of a print. A member may know better than the
file what printer and filament it suits, so those warn.

Whether there is enough filament on the shelf is a check too, once POP knows
the shelf (#78).
