//! Reading binary G-code (#206): PrusaSlicer's own `.bgcode`, files built
//! here to be hostile, and the reader fuzzed.
//!
//! The values expected of PrusaSlicer's file were read off it by hand in
//! Python (struct and zlib, each block's CRC32 checked), not from this
//! reader. The fuzzer is seeded: `POP_FUZZ_SEED=<n>` replays a run,
//! `POP_FUZZ_CASES` sets how many.

use std::io::Cursor;

use pop_gcode::{
    Metadata, SlicerKind,
    bgcode::{Error, read_bgcode},
};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn read(b: &[u8]) -> Result<Metadata, Error> {
    read_bgcode(Cursor::new(b), 1 << 20).map(|b| b.metadata)
}

/// A block as the format has it: header, parameters, data, CRC32.
fn block(kind: u16, compression: u16, params: &[u8], plain: &[u8]) -> Vec<u8> {
    let stored = match compression {
        0 => plain.to_vec(),
        1 => {
            use std::io::Write;
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(plain).unwrap();
            z.finish().unwrap()
        }
        _ => plain.to_vec(),
    };
    let mut b = Vec::new();
    b.extend_from_slice(&kind.to_le_bytes());
    b.extend_from_slice(&compression.to_le_bytes());
    b.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    if compression != 0 {
        b.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    }
    b.extend_from_slice(params);
    b.extend_from_slice(&stored);
    let crc = crc32fast::hash(&b);
    b.extend_from_slice(&crc.to_le_bytes());
    b
}

fn file(checksum: u16, blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut f = b"GCDE".to_vec();
    f.extend_from_slice(&1u32.to_le_bytes());
    f.extend_from_slice(&checksum.to_le_bytes());
    for b in blocks {
        f.extend_from_slice(b);
    }
    f
}

#[test]
fn prusaslicer_mk4s() {
    let m = read(&fixture("prusaslicer-mk4s.bgcode")).unwrap();
    let s = m.slicer.as_ref().unwrap();
    assert_eq!(s.kind, SlicerKind::PrusaSlicer);
    assert_eq!(s.version.as_deref(), Some("2.9.4"));
    assert_eq!(m.printer_model.as_deref(), Some("MK4S"));
    assert_eq!(m.nozzles_mm, [0.4]);
    assert_eq!(m.filaments[0].material.as_deref(), Some("PLA"));
    assert_eq!(m.filaments[0].grams, Some(0.96));
    assert_eq!(m.total_grams, Some(0.96));
    // "2m 12s", in the print metadata block, which PrusaSlicer deflates.
    assert_eq!(m.estimated_seconds, Some(132));
    // And the same as PrusaSlicer wrote the same plate as text.
    let text = pop_gcode::read(&fixture("prusaslicer-mk4s.gcode"));
    assert_eq!(m.printer_model, text.printer_model);
    assert_eq!(m.filaments, text.filaments);
    assert_eq!(m.estimated_seconds, text.estimated_seconds);
}

#[test]
fn a_file_built_here_reads_as_prusaslicers_does_with_and_without_checksums() {
    let blocks = [
        block(0, 0, &[0, 0], b"Producer=PrusaSlicer 2.9.4\n"),
        block(
            3,
            0,
            &[0, 0],
            b"printer_model=XL\nnozzle_diameter=0.6\nfilament_type=PETG\n",
        ),
        block(
            4,
            1,
            &[0, 0],
            b"filament used [g]=12.50\nestimated printing time (normal mode)=1h 2m 3s\n",
        ),
        block(1, 3, &[0, 0], b"not decoded"),
    ];
    for checksum in [0u16, 1] {
        let blocks: Vec<Vec<u8>> = blocks
            .iter()
            .map(|b| {
                if checksum == 0 {
                    b[..b.len() - 4].to_vec()
                } else {
                    b.clone()
                }
            })
            .collect();
        let m = read(&file(checksum, &blocks)).unwrap();
        assert_eq!(
            m.printer_model.as_deref(),
            Some("XL"),
            "checksum {checksum}"
        );
        assert_eq!(m.nozzles_mm, [0.6]);
        assert_eq!(m.filaments[0].material.as_deref(), Some("PETG"));
        assert_eq!(m.filaments[0].grams, Some(12.5));
        assert_eq!(m.estimated_seconds, Some(3723));
    }
}

#[test]
fn the_largest_png_picture_is_kept_within_the_limit() {
    let png = |n: usize| {
        let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
        p.resize(n, 0);
        p
    };
    let thumb = |format: u16, w: u16, body: &[u8]| {
        let mut params = format.to_le_bytes().to_vec();
        params.extend_from_slice(&w.to_le_bytes());
        params.extend_from_slice(&w.to_le_bytes());
        block(5, 0, &params, body)
    };
    let f = file(
        1,
        &[
            thumb(0, 16, &png(100)),
            thumb(0, 220, &png(2000)),
            // A QOI, wider: not a PNG, not kept.
            thumb(2, 440, b"qoif\0\0\0\0"),
            // Wider, but past the limit.
            thumb(0, 313, &png(5000)),
            // Narrower, after the widest: not kept over it.
            thumb(0, 100, &png(500)),
        ],
    );
    let got = read_bgcode(Cursor::new(&f), 3000).unwrap();
    assert_eq!(got.thumbnail.map(|t| t.len()), Some(2000));
}

#[test]
fn what_is_not_a_bgcode_pop_reads_is_refused() {
    let real = fixture("prusaslicer-mk4s.bgcode");
    assert_eq!(read(b"; a text G-code\nG28\n"), Err(Error::NotBgcode));
    assert_eq!(read(b"GCD"), Err(Error::NotBgcode));
    let mut v2 = real.clone();
    v2[4] = 2;
    assert_eq!(read(&v2), Err(Error::Unsupported("a version other than 1")));
    let mut ck = real.clone();
    ck[8] = 2;
    assert_eq!(
        read(&ck),
        Err(Error::Unsupported("a checksum other than CRC32"))
    );
    // A byte of the printer's block changed: its checksum no longer matches.
    let at = real.windows(10).position(|w| w == b"MK4S\nfilam").unwrap();
    let mut flipped = real.clone();
    flipped[at] = b'X';
    assert_eq!(
        read(&flipped),
        Err(Error::Corrupt("a block's checksum does not match"))
    );
    assert_eq!(
        read(&real[..200]),
        Err(Error::Corrupt("it ends partway through"))
    );
    assert_eq!(
        read(&file(1, &[block(9, 0, &[0, 0], b"x=1\n")])),
        Err(Error::Corrupt("a block of a type the format does not have"))
    );
}

#[test]
fn a_block_too_large_or_lying_about_its_size_is_refused_before_it_is_kept() {
    // Says it stores 2 MB: refused on its header, nothing read.
    let mut big = 3u16.to_le_bytes().to_vec();
    big.extend_from_slice(&0u16.to_le_bytes());
    big.extend_from_slice(&(2u32 << 20).to_le_bytes());
    assert_eq!(
        read(&file(1, &[big])),
        Err(Error::TooLarge("a metadata block"))
    );
    // Deflated, but says it inflates to more than it does.
    let mut lies = block(4, 1, &[0, 0], b"filament used [g]=1\n");
    lies[4..8].copy_from_slice(&999u32.to_le_bytes());
    let n = lies.len();
    let crc = crc32fast::hash(&lies[..n - 4]);
    lies[n - 4..].copy_from_slice(&crc.to_le_bytes());
    assert_eq!(
        read(&file(1, &[lies])),
        Err(Error::Corrupt("a block inflates to other than its size"))
    );
    // Heatshrink metadata is passed over, checked, not misread.
    let m = read(&file(1, &[block(3, 2, &[0, 0], b"printer_model=MK4\n")])).unwrap();
    assert_eq!(m.printer_model, None);
}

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

#[test]
fn the_reader_survives_whatever_a_file_holds() {
    let real = fixture("prusaslicer-mk4s.bgcode");
    let mut rng = Rng(seed());
    let cases: usize = std::env::var("POP_FUZZ_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    let (mut read_ok, mut refused) = (0, 0);
    for case in 0..cases {
        let mut a = real.clone();
        match rng.below(4) {
            0 | 1 => {
                for _ in 0..1 + rng.below(8) {
                    // The headers and metadata as often as the G-code.
                    let at = rng.below(a.len().min(6000));
                    a[at] = rng.next() as u8;
                }
            }
            2 => a.truncate(rng.below(a.len())),
            _ => {
                let at = 10 + rng.below(a.len().min(6000) - 14);
                let n = [0u32, 1, 0xffff, u32::MAX, rng.next() as u32][rng.below(5)];
                a[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
        }
        match read_bgcode(Cursor::new(&a), 1 << 20) {
            Ok(b) => {
                read_ok += 1;
                let m = &b.metadata;
                assert!(
                    m.total_grams.is_none_or(|g| g.is_finite() && g > 0.0),
                    "case {case}: {m:?}"
                );
                assert!(m.filaments.len() <= 32, "case {case}");
            }
            Err(_) => refused += 1,
        }
    }
    // A fuzzer that only ever sees refusals tests the first check alone.
    if cases >= 100 {
        assert!(
            read_ok > 0 && refused > 0,
            "read {read_ok}, refused {refused}"
        );
    }
}
