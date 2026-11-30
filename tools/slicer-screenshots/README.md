# Slicer screenshots (#42)

The screenshots on the phone's "Add POP to your slicer" steps
(`web/public/help/slicers`) were taken on 2026-11-30 from OrcaSlicer 2.5.0
(its AppImage, pinned by hash as `tools/slicer-fixtures/make.sh` pins it)
and PrusaSlicer 2.9.4 (Ubuntu's package), each set up against a running
POP, on a reaper Ubuntu 26.04 guest:

1. `setup.sh`, as root on the guest: the slicers, Xvfb, openbox, xdotool
   and ImageMagick. Generate the `en_US.UTF-8` locale too, or PrusaSlicer
   opens with a language error.
2. A display: `Xvfb :99 -screen 0 1440x900x24`, then `openbox` on it, and
   each slicer started with `DISPLAY=:99 LANG=en_US.UTF-8
   LIBGL_ALWAYS_SOFTWARE=1`.
3. A POP from the battery's release build, with a `pop.local` hosts entry,
   `public_url = "http://pop.local:8080"`, an admin made by
   `pop user create-admin`, and a key per slicer made through
   `POST /api/keys`.
4. Each slicer's first-run wizard (a Prusa CORE One; an Ender-3 V2), then
   the steps the page gives, driven by `xdotool` with a full-screen
   `import -window root` capture after each, looked at before the next.
   Each slicer's **Test** said it connected, and its upload of a 20 mm box
   (`tools/slicer-fixtures/box.py`) arrived in POP as the member's print.
5. `crop.sh` over the captures: each cropped to what it shows, the key
   blacked out, written as 8-bit PNG.

Taking them again after a slicer changes: the clicks are by screen
position, so look at each capture and adjust; `crop.sh`'s geometries
follow the captures' layout.
