// A print's drawing (#95), as POP stores and serves it: what
// crates/pop-gcode/src/drawing.rs writes, read back. Little-endian varints,
// signed values zigzagged, each value from the one before:
//
//   "POPDRAW" 1, file_bytes, layers,
//   per layer: z_um, offset, paths,
//     per path: points, per point: x, y (hundredths of a mm), offset.

/** A hundredth of a millimetre: what a point's coordinates count. */
export const UNIT_MM = 0.01;

export type DrawingLayer = {
  /** Its height, in millimetres. */
  z: number;
  /** Where it starts in the file. */
  offset: number;
  /** Its paths, each `[x0, y0, x1, y1, ...]` in millimetres. */
  paths: Float32Array[];
};

export type Drawing = {
  fileBytes: number;
  layers: DrawingLayer[];
  /** The part's extent on the bed, in millimetres. */
  bounds: { minX: number; minY: number; maxX: number; maxY: number; maxZ: number };
};

const MAGIC = [0x50, 0x4f, 0x50, 0x44, 0x52, 0x41, 0x57, 0x01]; // POPDRAW 1

/** The most points the screens draw: as many as POP stores at most. */
export const MAX_POINTS = 1_500_000;

/** Read a drawing, or null if `bytes` is not one: cut short, too large, or
 *  anything but what POP wrote. */
export function decode(bytes: Uint8Array): Drawing | null {
  if (bytes.length < MAGIC.length || MAGIC.some((b, i) => bytes[i] !== b)) return null;
  let at = MAGIC.length;
  // A varint, as a number: offsets and counts stay well under 2^53.
  const next = (): number | null => {
    let v = 0;
    let scale = 1;
    for (let i = 0; i < 8; i++) {
      if (at >= bytes.length) return null;
      const b = bytes[at++]!;
      v += (b & 0x7f) * scale;
      if ((b & 0x80) === 0) return v;
      scale *= 128;
    }
    return null;
  };
  const signed = (): number | null => {
    const u = next();
    if (u === null) return null;
    // Zigzag: even is positive, odd negative.
    return u % 2 === 0 ? u / 2 : -(u + 1) / 2;
  };
  const fileBytes = next();
  const count = next();
  if (fileBytes === null || count === null || count > 100_000) return null;
  const layers: DrawingLayer[] = [];
  let z = 0;
  let lo = 0;
  let x = 0;
  let y = 0;
  let o = 0;
  let points = 0;
  const bounds = { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity, maxZ: 0 };
  for (let l = 0; l < count; l++) {
    const dz = signed();
    const dlo = next();
    const np = next();
    if (dz === null || dlo === null || np === null) return null;
    z += dz;
    lo += dlo;
    const paths: Float32Array[] = [];
    for (let p = 0; p < np; p++) {
      const k = next();
      if (k === null) return null;
      points += k;
      if (points > MAX_POINTS) return null;
      const path = new Float32Array(k * 2);
      for (let i = 0; i < k; i++) {
        const dx = signed();
        const dy = signed();
        const doff = next();
        if (dx === null || dy === null || doff === null) return null;
        x += dx;
        y += dy;
        o += doff;
        const mx = x * UNIT_MM;
        const my = y * UNIT_MM;
        path[i * 2] = mx;
        path[i * 2 + 1] = my;
        if (mx < bounds.minX) bounds.minX = mx;
        if (mx > bounds.maxX) bounds.maxX = mx;
        if (my < bounds.minY) bounds.minY = my;
        if (my > bounds.maxY) bounds.maxY = my;
      }
      paths.push(path);
    }
    layers.push({ z: z / 1000, offset: lo, paths });
    bounds.maxZ = Math.max(bounds.maxZ, z / 1000);
  }
  if (at !== bytes.length || layers.length === 0 || points === 0) return null;
  return { fileBytes, layers, bounds };
}

/** Each layer's length drawn, in millimetres, and the whole's. */
export function lengths(d: Drawing): number[] {
  return d.layers.map((l) => {
    let len = 0;
    for (const p of l.paths) {
      for (let i = 2; i < p.length; i += 2) len += Math.hypot(p[i]! - p[i - 2]!, p[i + 1]! - p[i - 1]!);
    }
    return len;
  });
}
