# The drawing of a print (#95)

POP is the print host, so it has every print's sliced file. When a print
arrives, POP reads a drawing out of its G-code (`pop_gcode::drawing`), and
the screens draw the print building from it.

## What is drawn

- Only the extruding moves, split into layers at the slicer's own
  layer-change marks (`;LAYER_CHANGE`, `; CHANGE_LAYER`, `;LAYER:n`), or
  where the height changes in a file that has no marks. The purge line before
  the first mark isn't drawn.
- Each path is simplified to within 0.05 mm, an eighth of a 0.4 mm line.
- Plain G-code and each plate of a `.gcode.3mf` get a drawing. Binary G-code
  (`.bgcode`) doesn't: its moves are compressed and POP doesn't read them.
- A print of more than 1.5 million points after simplifying has no drawing,
  and is shown without one.

The drawing is kept with the print, then with its send
(`files/drawings/<send>`), and served as
`GET /api/printers/{bam_id}/drawing` (visibility class, as the tower is) while
the printer is on that print.

## How far along

Each tower printer's `drawing` in the live updates says which layer it is on,
how far along it, and where the nozzle is, by what the printer reports:

| Printer | Reports | Drawn |
|---|---|---|
| Klipper (Moonraker), OctoPrint, Marlin on USB | its place in the file | the exact layer and move |
| Bambu | its layer | that layer, and how far along it by how long the last layer took (approximate) |
| PrusaLink | how far through the print | as far into the file (approximate) |

A printer that isn't printing, or says it's printing while its place in the
file hasn't moved for 90 seconds, is shown stopped: the drawing stops and
dims, rather than carrying on as if all were well. A printer that reports no
place in its file can't be caught standing still this way.

It's a drawing of what the file says, not of what the printer did. The camera
shows that.

## On the screens

`web/src/lib/drawing/PrintDrawing.svelte` draws it, on the kiosk's "your
print", the phone's watch page and the tower's cards:

- **WebGL (three.js)** where the browser has it: a fixed three-quarter view,
  the geometry uploaded once and only how far along it changing. The
  printed layers are sage with a deeper shade every other layer, the one
  being printed is drawn up to the nozzle (coral), and what's to come is a
  faint dashed ghost. On the kiosk it turns slowly, and stays still when
  reduced motion is set.
- **A 2D canvas** otherwise, and always on the tower's cards (many small
  cards, too many for each to have its own WebGL): the part from above, the
  layer under this one, this one up to the nozzle, and the top layer's
  outline as the ghost.
- **Which, decided on the machine.** Where the browser draws WebGL in
  software (no GPU it uses: SwiftShader, llvmpipe), the drawing is 2D from
  the start. Where it has a GPU but the turning part's typical frame over
  its first 45 takes longer than a thirtieth of a second, it switches to 2D
  and stays there. On a machine with no GPU, turning 3D managed 7 frames a
  second and 2D 60 (`tools/drawing-bench`).
- Until the drawing arrives, or for a print POP has no drawing of, the
  printer's still picture.

`/bench/drawing` measures it on any machine (`tools/drawing-bench`). Not
measured yet: the tower's own machine (#241).

To tell whether a machine has a GPU the browser uses: `/bench/drawing`, or
`chrome://gpu`, names the renderer. In an LXC container, a GPU is there only
when the host passes `/dev/dri` in (`ls /dev/dri` shows `renderD128`); the
host's `lspci` shows what GPU it has.
