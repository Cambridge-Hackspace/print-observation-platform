//! A drawing of what a print lays down, layer by layer (#95), read from its
//! G-code once, when it is uploaded.
//!
//! Only the extruding moves are kept, split by layer and simplified
//! (Douglas–Peucker, to [`TOLERANCE`], well under a line width), with each
//! point's coordinates quantized to [`UNIT_MM`] and the byte offset in the
//! file of the move that ends there. So a printer's place in the file names
//! the layer it is on and how far along it, to the move ([`Drawing::locate`]).
//!
//! It is a drawing of what the file says, not of what the printer did, and
//! like the metadata ([`crate::read`]) it changes nothing: POP never slices
//! or rewrites a print.
//!
//! # Layers
//!
//! A file that marks its layer changes is split at its marks: PrusaSlicer,
//! SuperSlicer and OrcaSlicer write `;LAYER_CHANGE`, Bambu Studio `;
//! CHANGE_LAYER`, Cura `;LAYER:<n>`. A layer's offset is its mark's line.
//! What a file extrudes before its first mark (the purge line its start
//! G-code draws) is not the part, and is left out. A file with no marks is
//! split where the height it extrudes at changes, and a layer's offset is the
//! line of its first move.
//!
//! # What it reads
//!
//! `G0`/`G1` moves; `G2`/`G3` arcs given by `I`/`J` (one given by `R` is
//! drawn as its chord); `G90`/`G91`, `M82`/`M83`, `G92`. E moves relatively
//! under `G91` or `M83`, as Klipper has it (Marlin's `G90` would also undo an
//! `M83` before it; slicers set `M83` after `G90`, where the two agree).
//! `G28` is taken to home to 0. A move extrudes when it moves in X or Y and
//! its E goes forward. Anything else, firmware retraction and macros
//! included, moves nothing.

use std::fmt;

/// How finely a point is placed: a hundredth of a millimetre.
pub const UNIT_MM: f64 = 0.01;

/// How far a simplified path may stray from the file's, in [`UNIT_MM`]s:
/// 0.05 mm, an eighth of a 0.4 mm line.
pub const TOLERANCE: i64 = 5;

/// The longest line read; a longer one is skipped whole.
const MAX_LINE: usize = 4 * 1024;

/// The most points a path is read to before it is simplified and carried on
/// as a new one. Douglas–Peucker is quadratic at worst (a path every point of
/// which is a corner), so this bounds its cost to this many steps a point,
/// and one endless path holds this much and no more.
const MAX_RAW_PATH: usize = 512;

/// The most segments one arc is drawn with.
const MAX_ARC_SEGMENTS: usize = 720;

/// What a drawing may hold.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most points, after simplifying: past it, the print has no
    /// drawing ([`Error::TooLarge`]), and is shown as it is without one.
    pub max_points: usize,
    /// The most layers.
    pub max_layers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_points: 1_500_000,
            max_layers: 20_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// More than [`Limits`] allow, even simplified.
    TooLarge,
    /// No extruding move at all.
    Empty,
    /// A stored drawing that is not one ([`Drawing::decode`]).
    Malformed(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the print is too large to draw"),
            Self::Empty => f.write_str("the print extrudes nothing to draw"),
            Self::Malformed(why) => write!(f, "not a drawing: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A point on a path, in [`UNIT_MM`]s, and the byte offset in the file just
/// past the line of the move that ends there (for a path's first point, the
/// move that brought the nozzle to it): so a printer that has read the file
/// that far has made the move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// The height it is printed at, in micrometres.
    pub z_um: i32,
    /// Where in the file it starts.
    pub offset: u64,
    /// Its extruding paths, in the order they print; each has two points or
    /// more.
    pub paths: Vec<Vec<Point>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    /// How long the file is, in bytes.
    pub file_bytes: u64,
    /// Bottom to top.
    pub layers: Vec<Layer>,
}

/// Where a printer is in a drawing: the layer, how far along it by length
/// printed, from 0 to 1, and the nozzle's place in millimetres, when the
/// file position says it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub layer: usize,
    pub fraction: f64,
    pub nozzle: Option<(f64, f64)>,
}

impl Drawing {
    /// Read a whole file. For a large one, feed a [`Tracer`] in pieces.
    pub fn read(gcode: &[u8], limits: Limits) -> Result<Self, Error> {
        let mut t = Tracer::new(limits);
        t.push(gcode);
        t.finish()
    }

    pub fn points(&self) -> usize {
        self.layers
            .iter()
            .flat_map(|l| &l.paths)
            .map(Vec::len)
            .sum()
    }

    /// Where a printer `position` bytes into the file is. Before the first
    /// layer it is at the start of it; past the last, at its end.
    pub fn locate(&self, position: u64) -> Place {
        let Some(i) = self.layers.iter().rposition(|l| l.offset <= position) else {
            return Place {
                layer: 0,
                fraction: 0.0,
                nozzle: None,
            };
        };
        let layer = &self.layers[i];
        let total = length(layer);
        let mut done = 0.0;
        let mut nozzle = None;
        'paths: for path in &layer.paths {
            for w in path.windows(2) {
                let (a, b) = (w[0], w[1]);
                let seg = dist(a, b);
                if position >= b.offset {
                    done += seg;
                    nozzle = Some(b);
                    continue;
                }
                if position > a.offset {
                    // Partway along the move that ends at b: as far as its
                    // bytes are, which for one move is as far as it is.
                    let t = (position - a.offset) as f64 / (b.offset - a.offset) as f64;
                    done += seg * t;
                    let at = (
                        f64::from(a.x) + t * f64::from(b.x - a.x),
                        f64::from(a.y) + t * f64::from(b.y - a.y),
                    );
                    return Place {
                        layer: i,
                        fraction: frac(done, total),
                        nozzle: Some((at.0 * UNIT_MM, at.1 * UNIT_MM)),
                    };
                }
                break 'paths;
            }
        }
        Place {
            layer: i,
            fraction: if nozzle.is_none() {
                0.0
            } else {
                frac(done, total)
            },
            nozzle: nozzle.map(|p| (f64::from(p.x) * UNIT_MM, f64::from(p.y) * UNIT_MM)),
        }
    }
}

fn frac(done: f64, total: f64) -> f64 {
    if total <= 0.0 {
        1.0
    } else {
        (done / total).clamp(0.0, 1.0)
    }
}

fn dist(a: Point, b: Point) -> f64 {
    (f64::from(b.x) - f64::from(a.x)).hypot(f64::from(b.y) - f64::from(a.y))
}

fn length(layer: &Layer) -> f64 {
    layer
        .paths
        .iter()
        .flat_map(|p| p.windows(2))
        .map(|w| dist(w[0], w[1]))
        .sum()
}

/// Reads a drawing from G-code fed in pieces of any size. The pieces' sizes
/// never change what it reads.
#[derive(Debug)]
pub struct Tracer {
    limits: Limits,
    line: Vec<u8>,
    skipping: bool,
    /// Where the line being read starts in the file.
    line_start: u64,
    read: u64,
    m: Machine,
    /// The marks seen so far, and where the last one is.
    marks: usize,
    mark_at: u64,
    /// The path being drawn, unsimplified.
    open: Vec<Point>,
    open_key: Key,
    /// Simplified paths, in order, with the layer each belongs to.
    done: Vec<(Key, Vec<Point>)>,
    points: usize,
    too_large: bool,
}

/// What a path belongs to: the marks before it (and where the last is), and
/// the height it was drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Key {
    marks: usize,
    mark_at: u64,
    z_um: i32,
    /// Where the line of its first point's move starts.
    first: u64,
}

#[derive(Debug, Default)]
struct Machine {
    x: f64,
    y: f64,
    z: f64,
    e: f64,
    relative: bool,
    /// `M83`, and no `M82` since.
    m83: bool,
    /// Just past the line that last moved the nozzle, and where it starts.
    moved_at: u64,
    moved_line: u64,
}

impl Tracer {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            line: Vec::new(),
            skipping: false,
            line_start: 0,
            read: 0,
            m: Machine::default(),
            marks: 0,
            mark_at: 0,
            open: Vec::new(),
            open_key: Key::default(),
            done: Vec::new(),
            points: 0,
            too_large: false,
        }
    }

    /// Read the next piece of the file.
    pub fn push(&mut self, mut piece: &[u8]) {
        while !piece.is_empty() {
            let (upto, rest, ended) = match piece.iter().position(|&b| b == b'\n') {
                Some(i) => (&piece[..i], &piece[i + 1..], true),
                None => (piece, &[][..], false),
            };
            self.read += (upto.len() + usize::from(ended)) as u64;
            piece = rest;
            if !self.skipping {
                if self.line.len() + upto.len() > MAX_LINE {
                    self.skipping = true;
                    self.line.clear();
                } else {
                    self.line.extend_from_slice(upto);
                }
            }
            if ended {
                self.end_line();
                self.line_start = self.read;
            }
        }
    }

    /// The file has ended: its drawing.
    pub fn finish(mut self) -> Result<Drawing, Error> {
        self.end_line();
        self.close();
        if self.too_large {
            return Err(Error::TooLarge);
        }
        let by_marks = self.marks > 0;
        let mut layers: Vec<Layer> = Vec::new();
        let mut last: Option<Key> = None;
        for (key, path) in self.done {
            let new = match last {
                None => true,
                Some(l) if by_marks => key.marks != l.marks,
                Some(l) => key.z_um != l.z_um,
            };
            if new {
                if layers.len() == self.limits.max_layers {
                    return Err(Error::TooLarge);
                }
                layers.push(Layer {
                    z_um: key.z_um,
                    offset: if by_marks { key.mark_at } else { key.first },
                    paths: Vec::new(),
                });
            }
            layers.last_mut().expect("pushed").paths.push(path);
            last = Some(key);
        }
        if layers.is_empty() {
            return Err(Error::Empty);
        }
        Ok(Drawing {
            file_bytes: self.read,
            layers,
        })
    }

    fn end_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        if !std::mem::take(&mut self.skipping)
            && !self.too_large
            && let Ok(text) = std::str::from_utf8(&line)
        {
            self.line_text(text.trim());
        }
        self.line = line;
        self.line.clear();
    }

    fn line_text(&mut self, line: &str) {
        // Marks are where their line starts; moves, where it ends.
        let at = self.read;
        if line.starts_with(";LAYER_CHANGE")
            || line.starts_with("; CHANGE_LAYER")
            || line.starts_with(";LAYER:")
        {
            self.close();
            if self.marks == 0 {
                // The file marks its layers: what came before the first is
                // its purge line, and no part of the drawing.
                let before: usize = self.done.iter().map(|(_, p)| p.len()).sum();
                self.points -= before;
                self.done.clear();
            }
            self.marks += 1;
            self.mark_at = self.line_start;
            return;
        }
        let code = line.split(';').next().unwrap_or_default();
        let words = words(code);
        let Some(&(letter, n)) = words.first() else {
            return;
        };
        let get = |l: u8| words[1..].iter().find(|w| w.0 == l).map(|w| w.1);
        match (letter, n) {
            (b'G', 0.0 | 1.0) => self.line_move(at, get(b'X'), get(b'Y'), get(b'Z'), get(b'E')),
            (b'G', 2.0 | 3.0) => self.arc(at, n == 2.0, &get),
            (b'G', 28.0) => {
                self.close();
                // `G28 X Y` names its axes without numbers.
                let names = |l: u8| code.bytes().skip(1).any(|c| c.eq_ignore_ascii_case(&l));
                let all = !b"XYZ".iter().any(|&l| names(l));
                if all || names(b'X') {
                    self.m.x = 0.0;
                }
                if all || names(b'Y') {
                    self.m.y = 0.0;
                }
                if all || names(b'Z') {
                    self.m.z = 0.0;
                }
                self.m.moved_at = at;
                self.m.moved_line = self.line_start;
            }
            (b'G', 90.0) => self.m.relative = false,
            (b'G', 91.0) => self.m.relative = true,
            (b'M', 82.0) => self.m.m83 = false,
            (b'M', 83.0) => self.m.m83 = true,
            (b'G', 92.0) => {
                let none = words.len() == 1;
                if none || get(b'X').is_some() {
                    self.close();
                    self.m.x = get(b'X').unwrap_or(0.0);
                }
                if none || get(b'Y').is_some() {
                    self.close();
                    self.m.y = get(b'Y').unwrap_or(0.0);
                }
                if none || get(b'Z').is_some() {
                    self.close();
                    self.m.z = get(b'Z').unwrap_or(0.0);
                }
                if none || get(b'E').is_some() {
                    self.m.e = get(b'E').unwrap_or(0.0);
                }
            }
            _ => {}
        }
    }

    fn e_relative(&self) -> bool {
        self.m.relative || self.m.m83
    }

    /// Where an axis goes, given its word.
    fn to(&self, from: f64, word: Option<f64>) -> f64 {
        match word {
            None => from,
            Some(v) if self.m.relative => from + v,
            Some(v) => v,
        }
    }

    /// How far E goes forward, given its word.
    fn extrudes(&mut self, word: Option<f64>) -> bool {
        let Some(v) = word else {
            return false;
        };
        let de = if self.e_relative() {
            v
        } else {
            let d = v - self.m.e;
            self.m.e = v;
            d
        };
        de > 1e-9
    }

    fn line_move(
        &mut self,
        at: u64,
        x: Option<f64>,
        y: Option<f64>,
        z: Option<f64>,
        e: Option<f64>,
    ) {
        let (nx, ny, nz) = (
            self.to(self.m.x, x),
            self.to(self.m.y, y),
            self.to(self.m.z, z),
        );
        let extrudes = self.extrudes(e);
        let moves_xy = nx != self.m.x || ny != self.m.y;
        if extrudes && moves_xy {
            self.extrude_to(at, nz, &[(nx, ny)]);
        } else if moves_xy || nz != self.m.z {
            self.close();
        }
        self.m.x = nx;
        self.m.y = ny;
        self.m.z = nz;
        self.m.moved_at = at;
        self.m.moved_line = self.line_start;
    }

    fn arc(&mut self, at: u64, clockwise: bool, get: &dyn Fn(u8) -> Option<f64>) {
        let (sx, sy) = (self.m.x, self.m.y);
        let (ex, ey, ez) = (
            self.to(sx, get(b'X')),
            self.to(sy, get(b'Y')),
            self.to(self.m.z, get(b'Z')),
        );
        let extrudes = self.extrudes(get(b'E'));
        let points = match (get(b'I'), get(b'J')) {
            (None, None) => vec![(ex, ey)], // R, or nothing: its chord
            (i, j) => arc_points(
                (sx, sy),
                (ex, ey),
                (sx + i.unwrap_or(0.0), sy + j.unwrap_or(0.0)),
                clockwise,
            ),
        };
        if extrudes {
            self.extrude_to(at, ez, &points);
        } else {
            self.close();
        }
        self.m.x = ex;
        self.m.y = ey;
        self.m.z = ez;
        self.m.moved_at = at;
        self.m.moved_line = self.line_start;
    }

    fn extrude_to(&mut self, at: u64, z: f64, to: &[(f64, f64)]) {
        let z_um = quantize(z * 1000.0);
        let key = Key {
            marks: self.marks,
            mark_at: self.mark_at,
            z_um,
            first: self.m.moved_line,
        };
        let same = !self.open.is_empty()
            && self.open_key.marks == key.marks
            && self.open_key.z_um == key.z_um;
        if !same {
            self.close();
            self.open_key = key;
            self.open.push(Point {
                x: quantize(self.m.x / UNIT_MM),
                y: quantize(self.m.y / UNIT_MM),
                offset: self.m.moved_at,
            });
        }
        for &(x, y) in to {
            self.open.push(Point {
                x: quantize(x / UNIT_MM),
                y: quantize(y / UNIT_MM),
                offset: at,
            });
        }
        if self.open.len() >= MAX_RAW_PATH {
            // Carried on as a new path, from where this one ends: the
            // nozzle's place, and the line that took it there.
            self.close();
        }
    }

    /// End the path being drawn, simplified.
    fn close(&mut self) {
        let open = std::mem::take(&mut self.open);
        if open.len() < 2 || self.too_large {
            return;
        }
        let path = simplify(&open, TOLERANCE);
        if path.len() < 2 {
            return;
        }
        self.points += path.len();
        if self.points > self.limits.max_points {
            self.too_large = true;
            self.done.clear();
            return;
        }
        self.done.push((self.open_key, path));
    }
}

fn quantize(v: f64) -> i32 {
    // Saturating: a file's absurd coordinate is drawn at the edge of the
    // world, not wrapped round it.
    v.round() as i32
}

/// The points along an arc from `s` to `e` about `c`, `e` last, close enough
/// that no chord strays from it by more than [`TOLERANCE`].
fn arc_points(s: (f64, f64), e: (f64, f64), c: (f64, f64), clockwise: bool) -> Vec<(f64, f64)> {
    let r = (s.0 - c.0).hypot(s.1 - c.1);
    let a0 = (s.1 - c.1).atan2(s.0 - c.0);
    let a1 = (e.1 - c.1).atan2(e.0 - c.0);
    let mut sweep = a1 - a0;
    let tau = std::f64::consts::TAU;
    if clockwise {
        if sweep >= -1e-12 {
            sweep -= tau;
        }
    } else if sweep <= 1e-12 {
        sweep += tau;
    }
    let tol = TOLERANCE as f64 * UNIT_MM;
    let step = if r > tol {
        2.0 * (1.0 - tol / r).acos()
    } else {
        tau
    };
    let n = if step.is_finite() && step > 0.0 && r.is_finite() {
        ((sweep.abs() / step).ceil() as usize).clamp(1, MAX_ARC_SEGMENTS)
    } else {
        1
    };
    let mut out: Vec<(f64, f64)> = (1..n)
        .map(|k| {
            let a = a0 + sweep * k as f64 / n as f64;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect();
    out.push(e);
    out
}

/// Douglas–Peucker: the fewest of `points`, ends kept, that no dropped point
/// strays from by more than `tol`.
fn simplify(points: &[Point], tol: i64) -> Vec<Point> {
    let n = points.len();
    if n <= 2 {
        return points.to_vec();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    let tol2 = (tol * tol) as f64;
    while let Some((a, b)) = stack.pop() {
        let (mut far, mut at) = (-1.0f64, 0usize);
        for (i, p) in points.iter().enumerate().take(b).skip(a + 1) {
            let d = off_line2(*p, points[a], points[b]);
            if d > far {
                far = d;
                at = i;
            }
        }
        if far > tol2 {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// The square of how far `p` is from the segment `a`–`b`.
fn off_line2(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = (f64::from(p.x), f64::from(p.y));
    let (ax, ay) = (f64::from(a.x), f64::from(a.y));
    let (bx, by) = (f64::from(b.x), f64::from(b.y));
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    let (qx, qy) = (ax + t * dx, ay + t * dy);
    (px - qx).powi(2) + (py - qy).powi(2)
}

/// A line's words: each letter and the number after it. A word whose number
/// is not one is left out.
fn words(code: &str) -> Vec<(u8, f64)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i].to_ascii_uppercase();
        if !c.is_ascii_uppercase() {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < b.len() && matches!(b[end], b'0'..=b'9' | b'.' | b'-' | b'+') {
            end += 1;
        }
        if let Ok(v) = code[start..end].parse::<f64>()
            && v.is_finite()
        {
            out.push((c, v));
        }
        i = end.max(start);
    }
    out
}

// ---- the stored form -------------------------------------------------------
//
// Little-endian varints throughout; signed values zigzagged.
//
//   "POPDRAW" 1          magic and version
//   file_bytes           varint
//   layers               varint
//   per layer:
//     z_um               zigzag, from the layer before's
//     offset             varint, from the layer before's
//     paths              varint
//     per path:
//       points           varint
//       per point:
//         x, y           zigzag, from the point before's (across paths too)
//         offset         varint, from the point before's
//
// A point's offset never goes back: points are in file order.

const MAGIC: &[u8; 8] = b"POPDRAW\x01";

impl Drawing {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        put(&mut out, self.file_bytes);
        put(&mut out, self.layers.len() as u64);
        let (mut z, mut lo) = (0i64, 0u64);
        let (mut x, mut y, mut o) = (0i64, 0i64, 0u64);
        for l in &self.layers {
            put(&mut out, zig(i64::from(l.z_um) - z));
            z = l.z_um.into();
            put(&mut out, l.offset - lo);
            lo = l.offset;
            put(&mut out, l.paths.len() as u64);
            for p in &l.paths {
                put(&mut out, p.len() as u64);
                for pt in p {
                    put(&mut out, zig(i64::from(pt.x) - x));
                    put(&mut out, zig(i64::from(pt.y) - y));
                    put(&mut out, pt.offset - o);
                    (x, y, o) = (pt.x.into(), pt.y.into(), pt.offset);
                }
            }
        }
        out
    }

    /// Read a stored drawing back. Anything that is not one, cut short or
    /// claiming more than `limits`, is refused rather than read.
    pub fn decode(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        let rest = bytes
            .strip_prefix(MAGIC.as_slice())
            .ok_or(Error::Malformed("no magic"))?;
        let mut r = Reader { b: rest };
        let file_bytes = r.get()?;
        let n = r.count(limits.max_layers)?;
        let mut layers = Vec::new();
        let (mut z, mut lo) = (0i64, 0u64);
        let (mut x, mut y, mut o) = (0i64, 0i64, 0u64);
        let mut points = 0usize;
        for _ in 0..n {
            z = z
                .checked_add(unzig(r.get()?))
                .ok_or(Error::Malformed("z"))?;
            lo = lo.checked_add(r.get()?).ok_or(Error::Malformed("offset"))?;
            let np = r.count(limits.max_points)?;
            let mut paths = Vec::new();
            for _ in 0..np {
                let k = r.count(limits.max_points)?;
                points = points.saturating_add(k);
                if points > limits.max_points {
                    return Err(Error::TooLarge);
                }
                let mut path = Vec::new();
                for _ in 0..k {
                    x = x
                        .checked_add(unzig(r.get()?))
                        .ok_or(Error::Malformed("x"))?;
                    y = y
                        .checked_add(unzig(r.get()?))
                        .ok_or(Error::Malformed("y"))?;
                    o = o.checked_add(r.get()?).ok_or(Error::Malformed("offset"))?;
                    path.push(Point {
                        x: i32::try_from(x).map_err(|_| Error::Malformed("x"))?,
                        y: i32::try_from(y).map_err(|_| Error::Malformed("y"))?,
                        offset: o,
                    });
                }
                paths.push(path);
            }
            layers.push(Layer {
                z_um: i32::try_from(z).map_err(|_| Error::Malformed("z"))?,
                offset: lo,
                paths,
            });
        }
        if !r.b.is_empty() {
            return Err(Error::Malformed("bytes past the end"));
        }
        Ok(Self { file_bytes, layers })
    }
}

fn put(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn zig(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzig(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

struct Reader<'a> {
    b: &'a [u8],
}

impl Reader<'_> {
    fn get(&mut self) -> Result<u64, Error> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.b.split_first().ok_or(Error::Malformed("cut short"))?;
            self.b = rest;
            let bits = u64::from(byte & 0x7f);
            if shift == 63 && bits > 1 {
                return Err(Error::Malformed("a number past 64 bits"));
            }
            v |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(Error::Malformed("a number past 64 bits"))
    }

    /// A count, no more than `max`. Nothing is set aside for what it counts
    /// until it is read: a count is the stored drawing's claim.
    fn count(&mut self, max: usize) -> Result<usize, Error> {
        let n = self.get()?;
        if n > max as u64 {
            return Err(Error::TooLarge);
        }
        Ok(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> Point {
        Point { x, y, offset: 0 }
    }

    #[test]
    fn varints_round_trip_at_their_edges() {
        for v in [0u64, 1, 127, 128, 16383, 16384, u64::MAX] {
            let mut b = Vec::new();
            put(&mut b, v);
            assert_eq!(Reader { b: &b }.get(), Ok(v));
        }
        for v in [0i64, 1, -1, 63, -64, i64::MAX, i64::MIN] {
            assert_eq!(unzig(zig(v)), v);
        }
    }

    #[test]
    fn simplifying_keeps_corners_and_drops_what_lies_in_line() {
        let line: Vec<_> = (0..=100).map(|i| p(i * 10, 0)).collect();
        assert_eq!(simplify(&line, TOLERANCE), [p(0, 0), p(1000, 0)]);
        // A wobble within the tolerance goes; a corner past it stays.
        let wobble = [p(0, 0), p(500, TOLERANCE as i32), p(1000, 0)];
        assert_eq!(simplify(&wobble, TOLERANCE).len(), 2);
        let corner = [p(0, 0), p(500, TOLERANCE as i32 + 1), p(1000, 0)];
        assert_eq!(simplify(&corner, TOLERANCE).len(), 3);
    }

    #[test]
    fn an_arc_is_drawn_round_and_ends_where_it_says() {
        // A quarter circle of radius 10 mm about the origin, anticlockwise.
        let pts = arc_points((10.0, 0.0), (0.0, 10.0), (0.0, 0.0), false);
        assert_eq!(*pts.last().unwrap(), (0.0, 10.0));
        assert!(pts.len() > 4, "{}", pts.len());
        for (x, y) in &pts {
            assert!((x.hypot(*y) - 10.0).abs() < 1e-9);
            assert!(*x >= -1e-9 && *y >= -1e-9, "went the wrong way round");
        }
        // Clockwise, the same ends go the long way.
        let cw = arc_points((10.0, 0.0), (0.0, 10.0), (0.0, 0.0), true);
        assert!(cw.iter().any(|(x, y)| *x < -1.0 && *y < -1.0));
        // Ends at its start: a whole circle.
        let full = arc_points((10.0, 0.0), (10.0, 0.0), (0.0, 0.0), false);
        assert!(full.iter().any(|(x, _)| *x < -9.0));
    }

    #[test]
    fn words_are_read_with_or_without_spaces() {
        assert_eq!(
            words("G1X10.5 Y-2 E.25 F1200"),
            [
                (b'G', 1.0),
                (b'X', 10.5),
                (b'Y', -2.0),
                (b'E', 0.25),
                (b'F', 1200.0)
            ]
        );
        assert_eq!(words("g1 x1"), [(b'G', 1.0), (b'X', 1.0)]);
        assert_eq!(words("G1 X Y2"), [(b'G', 1.0), (b'Y', 2.0)]);
    }
}
