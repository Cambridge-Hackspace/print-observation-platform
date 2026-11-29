# Printers

How POP reaches each kind of printer: [Bambu](bambu.md),
[OctoPrint](octoprint.md), [PrusaLink](prusalink.md), [USB](usb.md).
Klipper printers are reached through Moonraker. Every driver reports into one state model (#25):
offline, idle, printing, paused, needs a hand, or done.

## What is on the bed

No printer can see its bed. A printer says a print is done, and some go back
to idle by themselves, but the print is still there until someone takes it
off. So POP keeps what is on each bed itself (#36):

- A print running (printing or paused) is on the bed.
- A print the printer says is done, or stopped for a hand, is on the bed.
- It stays there, whatever the printer says next, until someone says the bed
  is cleared at the kiosk (#47). That is recorded in the audit log.
- A cleared bed stays clear while the printer goes on saying that same print
  is done, as Moonraker and Bambu printers do until the next one starts.
- A new print begun on a bed POP thought taken replaces what POP thought was
  there: someone cleared it without saying.
- A printer POP has never seen print has a clear bed.

The tower and the phone app show a printer with a print on its bed as done,
"still on the bed", even once the printer itself says idle; and one whose bed
was cleared as free, even while the printer still says done. What is on each
bed outlives a restart of POP.

## Sending a print

A print is sent to a printer only when a member sends it at the kiosk (#45),
never staged on it early. In order:

1. The print is the member's own and waiting; the printer is on the tower,
   free (idle, or done with its bed cleared), and POP can send it prints.
2. The checks (docs/checks.md). One that blocks stops it. One that warns
   stops it until the member says to carry on, which is recorded.
3. The print is held for its send, so it goes once, and is not deleted or
   expired meanwhile. One held by a POP stopped mid-send is free again after
   ten minutes.
4. The printer is sent the file and starts it. A `.gcode.3mf` goes whole to
   a printer that takes one (Bambu), and as its plate's G-code to any other.
   Binary G-code (`.bgcode`, as PrusaSlicer writes for Prusa's newer
   printers) goes only to a printer that prints it, through PrusaLink: POP
   converts nothing, and says to slice it again for any other.
   If the printer refuses, what was uploaded is taken off it again.
5. Sent, it is recorded (who, what, which printer, when) and leaves the
   waiting list; the tower names whose print the printer is on. Not sent,
   the print is still waiting, and the printer is as it was.

Klipper printers (Moonraker), printers behind OctoPrint, and Prusa printers
through PrusaLink, Bambu printers (#32), and Marlin printers on USB (#34)
are sent prints. A printer may tidy the
name of a file it is given (OctoPrint turns spaces into underscores): POP
keeps the name the printer gave it, which is how the tower knows whose print
a printer is on.
