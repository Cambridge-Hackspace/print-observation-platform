// The drawing of a print (#95), read as POP serves it, and what of it is
// printed. The fixture is POP's own drawing of a real OrcaSlicer file
// (crates/pop-gcode/tests/drawing.rs writes it); the layer offsets expected
// are found here, in the G-code itself.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { decode, lengths } from './decode';
import { described, part, reached, scene } from './scene';

const bytes = new Uint8Array(readFileSync(new URL('./fixtures/orcaslicer-ender3v2.drawing', import.meta.url)));
const gcode = readFileSync(new URL('../../../../crates/pop-gcode/tests/fixtures/orcaslicer-ender3v2.gcode', import.meta.url));

/** Where each `;LAYER_CHANGE` line starts in the G-code. */
function marks(): number[] {
  const out: number[] = [];
  let at = 0;
  for (const line of gcode.toString('latin1').split('\n')) {
    if (line.startsWith(';LAYER_CHANGE')) out.push(at);
    at += line.length + 1;
  }
  return out;
}

describe('decode', () => {
  it('reads POP’s drawing of a real file: its ten layers, each where the file marks it', () => {
    const d = decode(bytes)!;
    expect(d).not.toBeNull();
    expect(d.fileBytes).toBe(gcode.length);
    expect(d.layers.map((l) => l.offset)).toEqual(marks());
    expect(d.layers).toHaveLength(10);
    // 0.2 mm layers, bottom to top.
    expect(d.layers.map((l) => Math.round(l.z * 10) / 10)).toEqual([0.2, 0.4, 0.6, 0.8, 1, 1.2, 1.4, 1.6, 1.8, 2]);
    // The 20 mm box: its top layer is as wide.
    const top = d.layers[9]!.paths.flatMap((p) => [...p].filter((_, i) => i % 2 === 0));
    expect(Math.max(...top) - Math.min(...top)).toBeCloseTo(20, 0);
  });

  it('refuses what is not a drawing, cut short, or longer than one', () => {
    expect(decode(new Uint8Array())).toBeNull();
    expect(decode(new TextEncoder().encode('POPDRAW\x02'))).toBeNull();
    for (const cut of [8, 9, bytes.length >> 1, bytes.length - 1]) expect(decode(bytes.slice(0, cut)), `cut at ${cut}`).toBeNull();
    const more = new Uint8Array(bytes.length + 1);
    more.set(bytes);
    expect(decode(more)).toBeNull();
  });
});

describe('scene', () => {
  const d = decode(bytes)!;
  const sc = scene(d);
  const lens = lengths(d);

  it('has every segment once, each along its layer as far as the layer goes', () => {
    const segments = d.layers.reduce((n, l) => n + l.paths.reduce((m, p) => m + p.length / 2 - 1, 0), 0);
    expect(sc.positions.length).toBe(segments * 6);
    // Each layer's last vertex is as far along as the layer is long.
    for (let li = 0; li < d.layers.length; li++) {
      let last = -1;
      for (let v = 0; v < sc.layer.length; v++) if (sc.layer[v] === li) last = v;
      expect(sc.along[last]).toBeCloseTo(lens[li]!, 3);
    }
    // Each segment starts where the one before it in its layer ends, and a
    // layer starts at 0.
    for (let v = 0; v < sc.layer.length; v += 2) {
      const first = v === 0 || sc.layer[v - 1] !== sc.layer[v];
      expect(sc.along[v], `vertex ${v}`).toBeCloseTo(first ? 0 : sc.along[v - 1]!, 4);
    }
    // At its layer's height.
    expect(sc.positions[2]).toBeCloseTo(d.layers[0]!.z, 5);
  });

  it('says what is printed, being printed and to come, from where the printer is', () => {
    const now = { layer: 4, layers: 10, fraction: 0.5, nozzle: null, approximate: false, stopped: false };
    const at = reached(sc, now);
    expect(at).toEqual({ layer: 4, upto: lens[4]! / 2 });
    expect(part(at, 3, lens[3]!)).toBe('printed');
    expect(part(at, 4, 0)).toBe('current');
    expect(part(at, 4, at.upto)).toBe('current');
    expect(part(at, 4, at.upto + 0.01)).toBe('ghost');
    expect(part(at, 5, 0)).toBe('ghost');
    // A layer past the drawing's is its last.
    expect(reached(sc, { ...now, layer: 40, fraction: 1 })).toEqual({ layer: 9, upto: lens[9]! });
  });

  it('tells a screen reader where it is, and when it is only about there or has stopped', () => {
    const now = { layer: 4, layers: 10, fraction: 0.5, nozzle: null, approximate: false, stopped: false };
    expect(described(now)).toBe('On layer 5 of 10, 50% through it.');
    expect(described({ ...now, approximate: true })).toBe('About on layer 5 of 10, 50% through it.');
    expect(described({ ...now, stopped: true })).toBe('Stopped on layer 5 of 10.');
  });
});
