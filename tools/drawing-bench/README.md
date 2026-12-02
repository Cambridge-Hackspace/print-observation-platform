# The live drawing's frame rate (#95)

`/bench/drawing` draws a 300-layer part as the kiosk's "your print" does
(WebGL, 220 px, turning), with the printer moving through every layer, and
counts the frames the browser shows for 15 seconds. It reports frames a
second, the slowest of each twenty frames, the slowest frame, and what drew
them: WebGL or 2D, and the GPU the browser names (`SwiftShader` or
`llvmpipe` is software, no GPU).

It draws it as the kiosk does: in 3D where the machine can, and in 2D
where the browser has no GPU it uses or 3D turns too slowly, saying which
and why.

Options, as a query: `mode=webgl` measures 3D however slow; `mode=2d`
draws it as a tower card does; `size=600` draws it bigger; `seconds=30`
measures for longer.

## On the tower's own machine

What counts is the machine that drives the tower's screen, in the browser
it runs (#10: Chromium in kiosk mode under `cage`). On it, open

    http://<POP's address>/bench/drawing

and read the result off the screen once it says **Done**. Do it with the
screen at its own resolution: a smaller window measures less.

## From any machine, in a browser it starts

With POP running at `POP_URL`:

    cd web
    POP_URL=http://127.0.0.1:8080 npx playwright test -c playwright.bench.config.ts

It prints a `BENCH` line for each: as the kiosk draws it, 3D however slow
at 220 and 600 px, and 2D at 84 px. It fails if nothing was drawn, or if,
left to choose, it kept 3D below 30 frames a second.
This measures the machine it runs on, which is not the kiosk's unless it
runs there.

## The part

`web/public/bench/cylinder-300.drawing` is POP's drawing of a 40 mm
cylinder, 60 mm tall (`cylinder.py`), sliced by PrusaSlicer 2.9.4 with its
defaults at 0.2 mm, 15% infill: 300 layers. Made again by

    python3 cylinder.py cylinder.stl
    prusa-slicer --export-gcode --layer-height 0.2 --first-layer-height 0.2 -o cylinder.gcode cylinder.stl
    cargo run -p pop-gcode --example draw -- cylinder.gcode ../../web/public/bench/cylinder-300.drawing
