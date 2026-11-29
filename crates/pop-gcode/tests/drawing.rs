//! The drawing of a print (#95), read from real files, from G-code written
//! here to pin each rule, and fuzzed.
//!
//! The layer counts expected here are each file's own: what its slicer
//! wrote in its header, read off by eye, and its layer-change marks,
//! counted below by a search of the file's lines that is this test's own,
//! not the reader's.
//!
//! The fuzzer is seeded: it prints its seed, and `POP_FUZZ_SEED=<n>` replays
//! a run exactly. `POP_FUZZ_CASES` sets how many files it tries.

use pop_gcode::drawing::{Drawing, Error, Limits, Point, TOLERANCE, Tracer, UNIT_MM};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Where each line starting with `mark` starts, by this test's own reading.
fn marks(file: &[u8], mark: &str) -> Vec<u64> {
    let mut at = 0u64;
    let mut out = Vec::new();
    for line in file.split(|&b| b == b'\n') {
        if line.starts_with(mark.as_bytes()) {
            out.push(at);
        }
        at += line.len() as u64 + 1;
    }
    out
}

fn draw(file: &[u8]) -> Drawing {
    Drawing::read(file, Limits::default()).unwrap()
}

#[test]
fn each_slicers_file_draws_as_many_layers_as_it_says_starting_at_its_marks() {
    for (name, mark, layers) in [
        // "; total layer number: 10"
        ("orcaslicer-ender3v2.gcode", ";LAYER_CHANGE", 10),
        // 2 mm at 0.2 mm, "; max_layer_z = 2"
        ("prusaslicer-mk4s.gcode", ";LAYER_CHANGE", 10),
        // "; total layers count = 10"
        ("superslicer-ender3v2.gcode", ";LAYER_CHANGE", 10),
        // "; total layer number: 10"
        ("bambustudio-a1mini.gcode", "; CHANGE_LAYER", 10),
        // ";LAYER_COUNT:18"
        ("cura-ender3.gcode", ";LAYER:", 18),
    ] {
        let file = fixture(name);
        let d = draw(&file);
        let at = marks(&file, mark);
        assert_eq!(at.len(), layers, "{name}: its marks");
        assert_eq!(d.layers.len(), layers, "{name}");
        let offsets: Vec<u64> = d.layers.iter().map(|l| l.offset).collect();
        assert_eq!(offsets, at, "{name}: each layer starts at its mark");
        assert_eq!(d.file_bytes, file.len() as u64, "{name}");
        // Bottom to top, and every layer has something in it.
        assert!(d.layers.windows(2).all(|w| w[0].z_um < w[1].z_um), "{name}");
        assert!(d.layers.iter().all(|l| !l.paths.is_empty()), "{name}");
        // The 20 x 20 mm box, wherever its bed puts it: its top layer is as
        // wide as it, and none below is much wider (its skirt or brim).
        let wide = |l: &pop_gcode::drawing::Layer| {
            let xs = l.paths.iter().flatten().map(|p| p.x);
            let (lo, hi) = (xs.clone().min().unwrap(), xs.max().unwrap());
            f64::from(hi - lo) * UNIT_MM
        };
        let top = wide(d.layers.last().unwrap());
        assert!(
            (19.0..=20.5).contains(&top),
            "{name}: its top is {top} mm wide"
        );
        for l in &d.layers {
            assert!(
                wide(l) < 40.0,
                "{name}: z {} is {} mm wide",
                l.z_um,
                wide(l)
            );
        }
    }
}

#[test]
fn a_3mfs_gcode_draws_as_its_gcode_does() {
    let mf = fixture("orcaslicer-ender3v2.gcode.3mf");
    let mut plate = Vec::new();
    pop_gcode::extract_plate(std::io::Cursor::new(mf), 1, 1 << 30, |piece| {
        plate.extend_from_slice(piece)
    })
    .unwrap();
    assert_eq!(draw(&plate), draw(&fixture("orcaslicer-ender3v2.gcode")));
}

#[test]
fn the_purge_line_before_the_first_mark_is_not_the_part() {
    let file = b"G90\nM83\nG1 X0 Y0 Z0.3\nG1 X100 E5\n;LAYER_CHANGE\nG1 X10 Y10\nG1 X20 E1\n";
    let d = draw(file);
    assert_eq!(d.layers.len(), 1);
    let xs: Vec<i32> = d.layers[0].paths[0].iter().map(|p| p.x).collect();
    assert_eq!(xs, [1000, 2000]);
}

#[test]
fn a_file_with_no_marks_is_split_where_its_height_changes() {
    let file = b"G90\nM82\nG92 E0\nG1 X0 Y0 Z0.2\nG1 X10 E1\nG1 Y10 E2\nG1 Z0.4\nG1 X0 E3\n";
    let d = draw(file);
    assert_eq!(d.layers.len(), 2);
    assert_eq!(d.layers[0].z_um, 200);
    assert_eq!(d.layers[1].z_um, 400);
    // Each starts at its first move's line.
    let s = std::str::from_utf8(file).unwrap();
    assert_eq!(d.layers[0].offset, s.find("G1 X0 Y0").unwrap() as u64);
    assert_eq!(d.layers[1].offset, s.find("G1 Z0.4").unwrap() as u64);
}

#[test]
fn only_what_extrudes_is_drawn() {
    // Absolute E: a travel, a retract, and a move with E going back aren't
    // extruding; relative positioning with G91 moves E relatively too.
    let file = b";LAYER_CHANGE\nG90\nM82\nG92 E0\nG1 X0 Y0 Z0.2\nG1 X10 E1\nG1 X20\nG1 E0.5\nG1 X30 E0.4\nG1 X40 E1.5\nG91\nG1 X10 E1\nG1 X10\nG1 X10 E-1\n";
    let d = draw(file);
    let xs: Vec<Vec<i32>> = d.layers[0]
        .paths
        .iter()
        .map(|p| p.iter().map(|q| q.x).collect())
        .collect();
    assert_eq!(xs, [vec![0, 1000], vec![3000, 5000]]);
}

#[test]
fn an_arc_extruding_is_drawn_round() {
    // A half circle of radius 10 mm about (10, 0), from (0, 0) to (20, 0),
    // clockwise: over the top.
    let file = b";LAYER_CHANGE\nG90\nM83\nG1 X0 Y0 Z0.2\nG2 X20 Y0 I10 J0 E2\n";
    let d = draw(file);
    let path = &d.layers[0].paths[0];
    assert!(path.len() > 8, "{}", path.len());
    let top = path.iter().map(|p| p.y).max().unwrap();
    assert!((995..=1000).contains(&top), "{top}");
    let end = std::str::from_utf8(file).unwrap().len() as u64;
    assert_eq!(
        *path.last().unwrap(),
        Point {
            x: 2000,
            y: 0,
            offset: end
        }
    );
}

#[test]
fn a_dropped_point_strays_no_further_than_the_tolerance() {
    // A gentle curve sampled every 0.1 mm: simplified, every original
    // point lies within the tolerance of the drawn path.
    let mut file = String::from(";LAYER_CHANGE\nG90\nM83\nG1 X0 Y0 Z0.2\n");
    let curve: Vec<(f64, f64)> = (0..=400)
        .map(|i| {
            let x = f64::from(i) * 0.1;
            (x, 5.0 * (x / 6.0).sin())
        })
        .collect();
    for (x, y) in &curve[1..] {
        file += &format!("G1 X{x:.3} Y{y:.3} E0.01\n");
    }
    let d = draw(file.as_bytes());
    let path = &d.layers[0].paths[0];
    assert!(
        path.len() < curve.len() / 4,
        "kept {} of {}",
        path.len(),
        curve.len()
    );
    for (x, y) in curve {
        let (px, py) = (x / UNIT_MM, y / UNIT_MM);
        let near = path
            .windows(2)
            .map(|w| seg_dist(px, py, w[0], w[1]))
            .fold(f64::INFINITY, f64::min);
        // Quantizing adds up to half a unit each way.
        assert!(near <= TOLERANCE as f64 + 1.0, "({x}, {y}) is {near} off");
    }
}

fn seg_dist(px: f64, py: f64, a: Point, b: Point) -> f64 {
    let (ax, ay, bx, by) = (
        f64::from(a.x),
        f64::from(a.y),
        f64::from(b.x),
        f64::from(b.y),
    );
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

#[test]
fn a_place_in_the_file_names_the_layer_and_how_far_along_it() {
    // Two layers, each a 10 mm square, four moves of 10 mm.
    let mut f = String::from("G90\nM83\n");
    for z in ["0.2", "0.4"] {
        f += ";LAYER_CHANGE\n";
        f += &format!("G1 X0 Y0 Z{z}\n");
        for (x, y) in [(10, 0), (10, 10), (0, 10), (0, 0)] {
            f += &format!("G1 X{x} Y{y} E0.5\n");
        }
        f += "G1 E-0.8\n";
    }
    let d = draw(f.as_bytes());
    // Where the n'th extruding line of the z'th layer starts.
    let line = |n: usize, z: usize| {
        let layer_at = f.match_indices(";LAYER_CHANGE").nth(z).unwrap().0;
        f[layer_at..].match_indices(" E0.5").nth(n).map(|(i, _)| {
            let end = layer_at + i;
            f[..end].rfind('\n').unwrap() as u64 + 1
        })
    };
    // The start of a layer: at its mark, nothing of it drawn.
    let at = d.locate(d.layers[1].offset);
    assert_eq!((at.layer, at.fraction), (1, 0.0));
    // Halfway through reading its second move: 1.5 moves of 4 done.
    let (a, b) = (line(1, 1).unwrap(), line(2, 1).unwrap());
    let at = d.locate(a + (b - a) / 2);
    assert_eq!(at.layer, 1);
    assert!((at.fraction - 1.5 / 4.0).abs() < 0.02, "{}", at.fraction);
    let (x, y) = at.nozzle.unwrap();
    assert!(
        (x - 10.0).abs() < 1e-9 && (y - 5.0).abs() < 0.3,
        "({x}, {y})"
    );
    // Its last move begun, then done: the layer is drawn whole, the
    // nozzle back home, while it retracts before the next.
    let at = d.locate(line(3, 0).unwrap() + 1);
    assert_eq!(at.layer, 0);
    assert!(at.fraction > 0.75 && at.fraction < 1.0, "{}", at.fraction);
    let retract = f.find("G1 E-0.8").unwrap() as u64;
    let at = d.locate(retract);
    assert_eq!(
        (at.layer, at.fraction, at.nozzle),
        (0, 1.0, Some((0.0, 0.0)))
    );
    let at = d.locate(d.layers[1].offset - 1);
    assert_eq!((at.layer, at.fraction), (0, 1.0));
    // Before the first layer, and past the end of the file.
    assert_eq!(d.locate(0).layer, 0);
    assert_eq!(d.locate(0).fraction, 0.0);
    let end = d.locate(d.file_bytes);
    assert_eq!((end.layer, end.fraction), (1, 1.0));
}

#[test]
fn a_print_too_large_to_draw_has_no_drawing() {
    let file = fixture("prusaslicer-mk4s.gcode");
    let points = draw(&file).points();
    let tight = Limits {
        max_points: points - 1,
        ..Limits::default()
    };
    assert_eq!(Drawing::read(&file, tight), Err(Error::TooLarge));
    let exact = Limits {
        max_points: points,
        ..Limits::default()
    };
    assert!(Drawing::read(&file, exact).is_ok());
    assert_eq!(
        Drawing::read(b"G1 X10\n", Limits::default()),
        Err(Error::Empty)
    );
}

#[test]
fn a_drawing_is_stored_and_read_back_whole_and_compactly() {
    for name in [
        "orcaslicer-ender3v2.gcode",
        "bambustudio-a1mini.gcode",
        "cura-ender3.gcode",
    ] {
        let file = fixture(name);
        let d = draw(&file);
        let bytes = d.encode();
        assert_eq!(
            Drawing::decode(&bytes, Limits::default()),
            Ok(d.clone()),
            "{name}"
        );
        // Smaller than the G-code it was drawn from by far.
        assert!(
            bytes.len() * 3 < file.len(),
            "{name}: {} of {}",
            bytes.len(),
            file.len()
        );
        // Cut short anywhere, it is refused, not misread.
        for cut in [0, 7, 8, bytes.len() / 2, bytes.len() - 1] {
            assert!(
                Drawing::decode(&bytes[..cut], Limits::default()).is_err(),
                "{name} cut at {cut}"
            );
        }
        let mut more = bytes.clone();
        more.push(0);
        assert!(Drawing::decode(&more, Limits::default()).is_err());
    }
}

#[test]
fn pieces_of_any_size_draw_the_same() {
    let file = fixture("superslicer-ender3v2.gcode");
    let whole = draw(&file);
    for size in [1, 7, 4096] {
        let mut t = Tracer::new(Limits::default());
        for piece in file.chunks(size) {
            t.push(piece);
        }
        assert_eq!(t.finish().unwrap(), whole, "pieces of {size}");
    }
}

// ---- the fuzzer ----------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn seed() -> u64 {
    let s = std::env::var("POP_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64
                | 1
        });
    eprintln!("SEED={s} (replay with POP_FUZZ_SEED={s})");
    s
}

const WORDS: &[&[u8]] = &[
    b"\n",
    b";LAYER_CHANGE\n",
    b"; CHANGE_LAYER\n",
    b";LAYER:",
    b"G0 ",
    b"G1 ",
    b"G2 ",
    b"G3 ",
    b"G28",
    b"G90\n",
    b"G91\n",
    b"G92 ",
    b"M82\n",
    b"M83\n",
    b"X",
    b"Y",
    b"Z",
    b"E",
    b"I",
    b"J",
    b"R",
    b"-",
    b".",
    b"0",
    b"0.2",
    b"10",
    b"-10",
    b"1e308",
    b"99999999999999999999",
    b"0.0000001",
    b";",
    b"\xff",
    b"\0",
];

fn mangle(rng: &mut Rng, fixtures: &[Vec<u8>]) -> Vec<u8> {
    let mut f = if rng.below(8) == 0 {
        Vec::new()
    } else {
        let src = &fixtures[rng.below(fixtures.len())];
        let a = rng.below(src.len() + 1);
        let b = a + rng.below(src.len() - a + 1);
        src[a..b].to_vec()
    };
    for _ in 0..rng.below(200) {
        let at = rng.below(f.len() + 1);
        match rng.below(3) {
            0 => {
                let w = WORDS[rng.below(WORDS.len())];
                f.splice(at..at, w.iter().copied());
            }
            1 if at < f.len() => f[at] = rng.next() as u8,
            _ if at < f.len() => {
                let n = rng.below((f.len() - at).min(64) + 1);
                f.drain(at..at + n);
            }
            _ => {}
        }
    }
    f
}

/// What every drawing must be, whatever file it came from.
fn sound(d: &Drawing, file_len: usize, limits: Limits) -> Result<(), String> {
    if d.file_bytes != file_len as u64 {
        return Err(format!("file_bytes {} of {file_len}", d.file_bytes));
    }
    if d.layers.is_empty() || d.layers.len() > limits.max_layers {
        return Err(format!("{} layers", d.layers.len()));
    }
    if d.points() > limits.max_points {
        return Err(format!("{} points", d.points()));
    }
    let mut last = 0u64;
    for (i, l) in d.layers.iter().enumerate() {
        if i > 0 && l.offset <= d.layers[i - 1].offset {
            return Err(format!("layer {i} starts before the one under it"));
        }
        if l.offset >= d.file_bytes {
            return Err(format!("layer {i} starts past the end"));
        }
        for p in &l.paths {
            if p.len() < 2 {
                return Err(format!("layer {i} has a path of {}", p.len()));
            }
            for pt in p {
                // Just past its line, which may be the file's last.
                if pt.offset < last || pt.offset > d.file_bytes {
                    return Err(format!(
                        "layer {i}: a point at {} after {last}, in {}",
                        pt.offset, d.file_bytes
                    ));
                }
                last = pt.offset;
            }
        }
    }
    Ok(())
}

#[test]
fn the_oracle_catches_a_drawing_that_goes_back_or_runs_over() {
    let file = fixture("orcaslicer-ender3v2.gcode");
    let good = draw(&file);
    let limits = Limits::default();
    assert_eq!(sound(&good, file.len(), limits), Ok(()));
    let mut back = good.clone();
    back.layers[3].paths[0][1].offset = 0;
    assert!(sound(&back, file.len(), limits).is_err());
    let mut over = good.clone();
    over.layers[2].offset = over.layers[1].offset;
    assert!(sound(&over, file.len(), limits).is_err());
    let mut past = good.clone();
    past.layers[9].paths[0][1].offset = past.file_bytes + 1;
    assert!(sound(&past, file.len(), limits).is_err());
    let mut lonely = good.clone();
    lonely.layers[0].paths[0].truncate(1);
    assert!(sound(&lonely, file.len(), limits).is_err());
    assert!(sound(&good, file.len() + 1, limits).is_err());
}

#[test]
fn fuzzed_files_draw_soundly_or_not_at_all() {
    let fixtures: Vec<Vec<u8>> = [
        "orcaslicer-ender3v2.gcode",
        "prusaslicer-mk4s.gcode",
        "bambustudio-a1mini.gcode",
        "cura-ender3.gcode",
    ]
    .iter()
    .map(|n| fixture(n))
    .collect();
    let cases: usize = std::env::var("POP_FUZZ_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let mut rng = Rng(seed());
    let limits = Limits {
        max_points: 20_000,
        max_layers: 200,
    };
    let (mut drawn, mut refused) = (0, 0);
    for case in 0..cases {
        let f = mangle(&mut rng, &fixtures);
        match Drawing::read(&f, limits) {
            Ok(d) => {
                drawn += 1;
                sound(&d, f.len(), limits).unwrap_or_else(|e| panic!("case {case}: {e}"));
                let bytes = d.encode();
                assert_eq!(
                    Drawing::decode(&bytes, limits).as_ref(),
                    Ok(&d),
                    "case {case}"
                );
                let _ = d.locate(rng.next() % (f.len() as u64 + 2));
            }
            Err(_) => refused += 1,
        }
        // And whatever is stored, a mangled drawing is refused or read, never
        // a panic.
        let mut stored = draw(&fixtures[0]).encode();
        for _ in 0..rng.below(8) {
            let at = rng.below(stored.len());
            stored[at] = rng.next() as u8;
        }
        let _ = Drawing::decode(&stored, limits);
    }
    // A fuzzer that only ever sees refusals tests the refusing alone.
    assert!(drawn > cases / 10, "drew {drawn}, refused {refused}");
}

#[test]
fn a_path_too_long_to_hold_is_carried_on_unbroken() {
    // 100,000 moves round a zigzag, 0.5 mm along and 2 mm across each, one
    // path, longer than is held at once: drawn as paths that meet end to
    // end, and every corner kept.
    let mut f = String::from(";LAYER_CHANGE\nG90\nM83\nG1 X0 Y0 Z0.2\n");
    for i in 1..=100_000u32 {
        f += &format!("G1 X{}.{} Y{} E0.01\n", i / 2, (i % 2) * 5, (i % 2) * 2);
    }
    let d = draw(f.as_bytes());
    let paths = &d.layers[0].paths;
    assert!(paths.len() > 1, "held whole");
    for w in paths.windows(2) {
        assert_eq!(w[0].last(), w[1].first(), "a gap between paths");
    }
    let corners = paths.iter().map(|p| p.len() - 1).sum::<usize>();
    assert_eq!(corners, 100_000);
}

#[test]
fn priming_where_it_stands_draws_nothing() {
    // E forward with no move in X or Y: a prime, or a retract undone.
    let file = b";LAYER_CHANGE\nM83\nG1 X5 Y5 Z0.2\nG1 E3\nG1 X10 Y10\nG1 E0.8\nG1 X20 E1\n";
    let d = draw(file);
    let paths: Vec<Vec<(i32, i32)>> = d.layers[0]
        .paths
        .iter()
        .map(|p| p.iter().map(|q| (q.x, q.y)).collect())
        .collect();
    assert_eq!(paths, [vec![(1000, 1000), (2000, 1000)]]);
}

#[test]
fn g92_and_g28_set_where_e_and_the_nozzle_are() {
    // Absolute E reset by G92 goes forward from 0 again; G28 homes the
    // axes it names to 0, where the next path starts, and leaves Z be.
    let file = b";LAYER_CHANGE\nG90\nM82\nG1 X5 Y5 Z0.2\nG1 X10 E10\nG92 E0\nG1 X15 E1\nG28 X Y\nG1 X3 E2\n";
    let d = draw(file);
    let paths: Vec<Vec<(i32, i32)>> = d.layers[0]
        .paths
        .iter()
        .map(|p| p.iter().map(|q| (q.x, q.y)).collect())
        .collect();
    assert_eq!(
        paths,
        [vec![(500, 500), (1500, 500)], vec![(0, 0), (300, 0)]]
    );
    // A file with no marks splits where its height changes: one that homed
    // Z too would.
    let unmarked = &file[";LAYER_CHANGE\n".len()..];
    assert_eq!(draw(unmarked).layers.len(), 1);
    let homes_z = std::str::from_utf8(unmarked)
        .unwrap()
        .replace("G28 X Y", "G28");
    assert_eq!(draw(homes_z.as_bytes()).layers.len(), 2);
}

#[test]
fn a_stored_drawing_claiming_more_than_it_holds_is_refused_unread() {
    // Two to the forty layers, in a handful of bytes, with limits that
    // would allow them: refused for want of the bytes, not allocated for.
    let mut bytes = b"POPDRAW\x01\x00".to_vec();
    bytes.extend([0x80, 0x80, 0x80, 0x80, 0x80, 0x20]);
    let open = Limits {
        max_points: usize::MAX,
        max_layers: usize::MAX,
    };
    assert!(matches!(
        Drawing::decode(&bytes, open),
        Err(Error::Malformed(_))
    ));
    // And one with more points than the reader allows is refused as too
    // large, however well formed.
    let d = draw(&fixture("cura-ender3.gcode"));
    let tight = Limits {
        max_points: d.points() - 1,
        ..Limits::default()
    };
    assert_eq!(Drawing::decode(&d.encode(), tight), Err(Error::TooLarge));
}

#[test]
fn the_web_apps_fixture_is_this_readers_drawing() {
    // The web app's decoder is tested on a drawing this wrote, of a real
    // file: POP_WRITE_FIXTURES=1 writes it again after a change here.
    let path = format!(
        "{}/../../web/src/lib/drawing/fixtures/orcaslicer-ender3v2.drawing",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = draw(&fixture("orcaslicer-ender3v2.gcode")).encode();
    if std::env::var_os("POP_WRITE_FIXTURES").is_some() {
        std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
    }
    let kept = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(
        kept == bytes,
        "{path} is stale: run with POP_WRITE_FIXTURES=1"
    );
}
