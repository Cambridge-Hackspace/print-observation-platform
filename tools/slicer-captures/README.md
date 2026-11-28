# Slicer captures

What PrusaSlicer, SuperSlicer, OrcaSlicer and Cura send to an OctoPrint,
recorded byte for byte, for `crates/pop-server/tests/slicer_uploads.rs`
(#37). The recordings are in `crates/pop-server/tests/fixtures/slicer-uploads/`.

The slicers upload only from their windows, so the requests were not taken
from the running programs. Each was sent instead by `replay.c`, which makes
the libcurl calls each slicer's `src/slic3r/Utils/Http.cpp` and
`OctoPrint.cpp` make at its pinned version:

- **Its user agent** (`PrusaSlicer/2.9.4`, `SuperSlicer/2.5.59.13`,
  `OrcaSlicer/2.5.0`) and its `X-Api-Key`.
- **Its fields, in its order:** `print` ("true" for Upload and print),
  `path` (empty: no folder), OrcaSlicer's `plateindex` for a
  `.gcode.3mf`, then the file.
- **The file as each adds it:** `curl_formadd` with `CURLFORM_STREAM`,
  `CURLFORM_CONTENTSLENGTH` and `application/octet-stream`.

The connection test, `GET /api/version`, is replayed too. Each slicer asks
it before every upload, and refuses a host whose `text` does not start
"OctoPrint".

`record.py` answers as OctoPrint 1.10 does and writes each request as it
arrived. The files uploaded are the slicer fixtures in
`crates/pop-gcode/tests/fixtures/`, and the key recorded is `CAPTURED-KEY`,
which the tests swap for a live one.

These were made on 2026-11-27 with libcurl 8.18.0 (Ubuntu 26.04). The
slicers bundle their own libcurl, so the boundary's form and the headers
libcurl adds may differ in their builds. The fields, their order, the part
headers and the file are theirs.

## Making them again

On a throwaway Linux machine with `gcc`, `libcurl4-openssl-dev` and
`python3`:

```sh
gcc -O2 -o replay replay.c -lcurl -Wno-deprecated-declarations
python3 record.py 18765 caps &
U=http://127.0.0.1:18765
./replay $U/api/version PrusaSlicer/2.9.4 CAPTURED-KEY get
./replay $U/api/files/local PrusaSlicer/2.9.4 CAPTURED-KEY post \
  print=false path= file=prusaslicer-mk4s.gcode:plate_0.2mm_PLA_MK4S_2m.gcode
```

and so on for each slicer, as the test file names them.

## Cura

Cura reaches an OctoPrint through a third-party plugin, fieldOfView's
OctoPrint Connection (v3.7.3, in Cura 5.14.0). It runs only inside Cura, so
`cura_qt.py` makes the Qt calls its code makes, in its order: the add-printer
dialog's key check (`GET /api/settings`), the printer and job it polls, the
upload as "Queue job" sends it (a `path` part, then the file), and its
`{"command": "select"}` to the end point it cuts from the upload's
`Location`. The module's docstring names the source each comes from.

`record.py` answers the upload with an absolute `Location`, as OctoPrint
does: Qt drops one without a scheme, which is how POP's first answer was
found wanting.

These were made on 2026-11-28 with Ubuntu 26.04's PyQt6 and Qt 6.10.2. Cura
bundles its own Qt, so its headers may differ in small ways; the parts,
their headers and the file are the plugin's.

```sh
apt-get install python3-pyqt6
python3 record.py 18765 caps &
QT_QPA_PLATFORM=offscreen python3 cura_qt.py http://127.0.0.1:18765 \
  CAPTURED-KEY cura-ender3.gcode CE3_box.gcode
```

The requests land in `caps/` in order, as `cura-settings.http`,
`cura-printer.http`, `cura-job.http`, `cura-upload.http` and
`cura-select.http`.
