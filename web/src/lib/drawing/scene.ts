// What of a print's drawing (#95) is printed, being printed, and still to
// come, as the printer's place on it says: one rule for both renderers.

import type { DrawingNow } from '../generated/DrawingNow';
import { lengths, type Drawing } from './decode';

export type Part = 'printed' | 'current' | 'ghost';

/** A drawing made ready to draw: every segment once, with its layer and how
 *  far along that layer it ends. */
export type Scene = {
  drawing: Drawing;
  /** Each layer's length, in millimetres. */
  lengths: number[];
  /** `[x0, y0, z0, x1, y1, z1]` per segment, in millimetres. */
  positions: Float32Array;
  /** Per vertex: its layer. */
  layer: Float32Array;
  /** Per vertex: how far along its layer it is, in millimetres. */
  along: Float32Array;
};

export function scene(drawing: Drawing): Scene {
  let segments = 0;
  for (const l of drawing.layers) for (const p of l.paths) segments += p.length / 2 - 1;
  const positions = new Float32Array(segments * 6);
  const layer = new Float32Array(segments * 2);
  const along = new Float32Array(segments * 2);
  let s = 0;
  drawing.layers.forEach((l, li) => {
    let done = 0;
    for (const p of l.paths) {
      for (let i = 2; i < p.length; i += 2) {
        const [x0, y0, x1, y1] = [p[i - 2]!, p[i - 1]!, p[i]!, p[i + 1]!];
        positions.set([x0, y0, l.z, x1, y1, l.z], s * 6);
        layer[s * 2] = li;
        layer[s * 2 + 1] = li;
        along[s * 2] = done;
        done += Math.hypot(x1 - x0, y1 - y0);
        along[s * 2 + 1] = done;
        s++;
      }
    }
  });
  return { drawing, lengths: lengths(drawing), positions, layer, along };
}

/** How far the printer is: its layer, and how far along it in millimetres. */
export function reached(sc: Scene, now: DrawingNow): { layer: number; upto: number } {
  const layer = Math.min(Math.max(now.layer, 0), sc.lengths.length - 1);
  return { layer, upto: now.fraction * (sc.lengths[layer] ?? 0) };
}

/** Which part a point `along` its layer `layer` is in. */
export function part(at: { layer: number; upto: number }, layer: number, along: number): Part {
  if (layer < at.layer) return 'printed';
  if (layer === at.layer && along <= at.upto) return 'current';
  return 'ghost';
}

/** What a screen reader is told of it. */
export function described(now: DrawingNow): string {
  const of = `layer ${now.layer + 1} of ${now.layers}`;
  if (now.stopped) return `Stopped on ${of}.`;
  return `${now.approximate ? 'About on' : 'On'} ${of}, ${Math.round(now.fraction * 100)}% through it.`;
}
