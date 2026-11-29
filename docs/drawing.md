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
