# USB printers

A printer with only a USB port, running Marlin, is plugged into the kiosk box,
and POP is its print host (#34): it streams the G-code itself, line by line.

## Setting one up

In BAM!, set the printer's `connection` to `usb_serial` and its `address` to
its device on the kiosk box, such as `/dev/ttyACM0`. A printer that talks at
another speed than 115200 baud says so after an `@`: `/dev/ttyUSB0@250000`.
The user POP runs as needs to read and write the device (on Debian, by being
in the `dialout` group).

When POP opens the port the printer resets and greets it. POP then asks the
firmware what it is (`M115`), and logs its name. The printer reads offline
while POP can't open the port, and POP keeps trying.

## How a print is sent

A print is sent as text G-code: comments and blank lines are left out. Each
line goes as `N<n> <command>*<checksum>`, and the next only once the printer
says `ok`, so the printer's own buffer never overflows.

- **A line the printer asks for again** (`Resend:`, after a line arrived
  corrupted or out of order) is sent again from there.
- **An `ok` that never comes** isn't taken to mean the line was lost: after a
  minute with no word from the printer, POP sends the same line again under
  the same number. A printer that never had it runs it; one that had it says
  so and asks for the next. A long move or a heat-up doesn't trip this:
  Marlin says it's busy every few seconds, and any word counts. After five
  minutes of silence, POP takes the printer as gone.

So no line is skipped or run twice, whatever the cable does to them. Progress
is how much of the file the printer has taken.

## When it needs a hand

- **A firmware error** (a thermal error, `kill()`): the printer has halted,
  and the print has stopped. The tower says it needs a hand, in the printer's
  words. It reads so until the printer is reset, which reconnects it.
- **A pause the printer asks for** (`//action:pause`, as when its filament
  runs out): POP stops streaming and keeps its place, and the printer needs a
  hand. POP doesn't resume a print yet.

A print sent while the printer prints, or needs a hand, is refused.

## What is not proven yet

The driver is tested against POP's fake Marlin printer
(`crates/pop-printers/src/fakes/marlin.rs`), which checks lines as Marlin
does and loses, corrupts and delays them. That a real port opens and keeps up,
and that every Marlin build answers as the fake does, is not yet tested.
