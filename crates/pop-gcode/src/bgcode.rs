//! Reading binary G-code (`.bgcode`, #206), as PrusaSlicer writes it for the
//! MK4, MK4S, MK3.9, XL and CORE One by default.
//!
//! The format is Prusa's published specification (libbgcode,
//! doc/specifications.md), and where that leaves a question, libbgcode's own
//! code (src/LibBGCode/core): a 10-byte file header (`GCDE`, a version, a
//! checksum type), then blocks, each a header (type, compression, sizes),
//! its parameters, its data, and a CRC32 over all three when the file says
//! so. Every metadata block comes before the first G-code block, so reading
//! stops there: the G-code itself (heatshrink-compressed, MeatPack-encoded)
//! is never decoded.
//!
//! The metadata blocks are INI (`key=value` lines), with the same keys a text
//! G-code carries as comments, so they are read by the same [`Scanner`]. The
//! file metadata block's `Producer` names the slicer.
//!
//! Every size is checked before anything is read or inflated, and inflating
//! stops at the size the block says. A block compressed in a way POP does not
//! read (heatshrink) is checked and passed over: what it says is missing.

use std::io::Read;

use crate::{Metadata, Scanner};

const MAGIC: &[u8; 4] = b"GCDE";
/// The most a metadata block may hold, inflated.
const MAX_METADATA: u64 = 1 << 20;
/// The most blocks read before the G-code: PrusaSlicer writes about ten.
const MAX_BLOCKS: usize = 256;

/// Why a `.bgcode` was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not binary G-code at all.
    NotBgcode,
    /// A version or a checksum type this does not know.
    Unsupported(&'static str),
    /// Damaged: cut short, a checksum that does not match, a block that is
    /// not what it says.
    Corrupt(&'static str),
    /// Larger than POP reads.
    TooLarge(&'static str),
    /// The file could not be read.
    Unreadable(std::io::ErrorKind),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotBgcode => {
                f.write_str("this is not binary G-code: it does not start with GCDE")
            }
            Self::Unsupported(what) => {
                write!(f, "this .bgcode uses {what}, which POP does not read")
            }
            Self::Corrupt(what) => write!(f, "this .bgcode is damaged: {what}"),
            Self::TooLarge(what) => write!(f, "this .bgcode is too large: {what}"),
            Self::Unreadable(kind) => write!(f, "the file could not be read: {kind}"),
        }
    }
}

impl std::error::Error for Error {}

/// What a `.bgcode` says, and the largest PNG picture it carries within the
/// limit.
#[derive(Debug, Clone, PartialEq)]
pub struct Bgcode {
    pub metadata: Metadata,
    pub thumbnail: Option<Vec<u8>>,
}

fn io(e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::UnexpectedEof => Error::Corrupt("it ends partway through"),
        k => Error::Unreadable(k),
    }
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

const FILE_METADATA: u16 = 0;
const GCODE: u16 = 1;
const SLICER_METADATA: u16 = 2;
const PRINTER_METADATA: u16 = 3;
const PRINT_METADATA: u16 = 4;
const THUMBNAIL: u16 = 5;

/// Read a `.bgcode`'s metadata, and its picture if within `thumbnail_bytes`.
pub fn read_bgcode<R: Read>(mut r: R, thumbnail_bytes: u64) -> Result<Bgcode, Error> {
    let mut head = [0u8; 10];
    r.read_exact(&mut head).map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => Error::NotBgcode,
        _ => io(e),
    })?;
    if &head[..4] != MAGIC {
        return Err(Error::NotBgcode);
    }
    if u32_at(&head, 4) != 1 {
        return Err(Error::Unsupported("a version other than 1"));
    }
    let crc = match u16_at(&head, 8) {
        0 => false,
        1 => true,
        _ => return Err(Error::Unsupported("a checksum other than CRC32")),
    };

    let mut scanner = Scanner::new();
    let mut thumbnail: Option<(u32, Vec<u8>)> = None;
    for _ in 0..MAX_BLOCKS {
        // The block header: 8 bytes, 12 when compressed.
        let mut bh = [0u8; 12];
        match r.read_exact(&mut bh[..8]) {
            Ok(()) => {}
            // A file of metadata alone, ended cleanly between blocks.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(io(e)),
        }
        let kind = u16_at(&bh, 0);
        let compression = u16_at(&bh, 2);
        let size = u64::from(u32_at(&bh, 4));
        let header_len = if compression == 0 { 8 } else { 12 };
        if compression != 0 {
            r.read_exact(&mut bh[8..12]).map_err(io)?;
        }
        let stored = if compression == 0 {
            size
        } else {
            u64::from(u32_at(&bh, 8))
        };
        let params_len = match kind {
            THUMBNAIL => 6,
            FILE_METADATA | GCODE | SLICER_METADATA | PRINTER_METADATA | PRINT_METADATA => 2,
            _ => return Err(Error::Corrupt("a block of a type the format does not have")),
        };
        if kind == GCODE {
            // Every block after this one is G-code: what POP reads is read.
            break;
        }
        // Refused on its header alone: nothing of it read. A picture larger
        // than POP keeps is still read through, to check it and to reach
        // the next block.
        if kind != THUMBNAIL && (stored > MAX_METADATA || size > MAX_METADATA) {
            return Err(Error::TooLarge("a metadata block"));
        }
        let keep = match kind {
            THUMBNAIL => thumbnail_bytes,
            _ => MAX_METADATA,
        };
        let mut params = [0u8; 6];
        r.read_exact(&mut params[..params_len]).map_err(io)?;
        let mut data = Vec::new();
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&bh[..header_len]);
        hasher.update(&params[..params_len]);
        let mut taken = (&mut r).take(stored);
        let mut buf = [0u8; 64 * 1024];
        let mut read = 0u64;
        loop {
            let n = taken.read(&mut buf).map_err(io)?;
            if n == 0 {
                break;
            }
            read += n as u64;
            hasher.update(&buf[..n]);
            if stored <= keep {
                data.extend_from_slice(&buf[..n]);
            }
        }
        if read != stored {
            return Err(Error::Corrupt("it ends partway through"));
        }
        if crc {
            let mut sum = [0u8; 4];
            r.read_exact(&mut sum).map_err(io)?;
            if u32::from_le_bytes(sum) != hasher.finalize() {
                return Err(Error::Corrupt("a block's checksum does not match"));
            }
        }
        if stored > keep || size > keep {
            continue;
        }
        let plain = match compression {
            0 => data,
            1 => {
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(&data[..])
                    .take(size + 1)
                    .read_to_end(&mut out)
                    .map_err(|_| Error::Corrupt("a block does not inflate"))?;
                if out.len() as u64 != size {
                    return Err(Error::Corrupt("a block inflates to other than its size"));
                }
                out
            }
            // Heatshrink: passed over, checked.
            2 | 3 => continue,
            _ => {
                return Err(Error::Corrupt(
                    "a block compressed by no algorithm the format has",
                ));
            }
        };
        match kind {
            THUMBNAIL => {
                let (format, width) = (u16_at(&params, 0), u16_at(&params, 2));
                let png = format == 0 && plain.starts_with(b"\x89PNG\r\n\x1a\n");
                if png
                    && thumbnail
                        .as_ref()
                        .is_none_or(|(w, _)| u32::from(width) > *w)
                {
                    thumbnail = Some((u32::from(width), plain));
                }
            }
            _ => {
                // INI, as a text G-code's comments: the same keys.
                for line in plain.split(|b| *b == b'\n') {
                    let line = line.strip_suffix(b"\r").unwrap_or(line);
                    let Some(eq) = line.iter().position(|b| *b == b'=') else {
                        continue;
                    };
                    let (k, v) = (&line[..eq], &line[eq + 1..]);
                    let mut comment = if kind == FILE_METADATA && k == b"Producer" {
                        b"; generated by ".to_vec()
                    } else {
                        let mut c = b"; ".to_vec();
                        c.extend_from_slice(k);
                        c.extend_from_slice(b" = ");
                        c
                    };
                    comment.extend_from_slice(v);
                    comment.push(b'\n');
                    scanner.push(&comment);
                }
            }
        }
    }
    Ok(Bgcode {
        metadata: scanner.finish(),
        thumbnail: thumbnail.map(|(_, p)| p),
    })
}
