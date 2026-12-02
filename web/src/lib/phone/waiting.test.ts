import { describe, expect, it } from 'vitest';
import { facts, grams, ordered, waits } from './waiting';
import type { Print } from '../generated/Print';
import type { PrintPlate } from '../generated/PrintPlate';

const plate: PrintPlate = {
  index: 1,
  slicer: 'PrusaSlicer 2.9.4',
  printer_model: 'MK4S',
  nozzles_mm: [0.4],
  estimated_seconds: 2 * 3600 + 41 * 60,
  filaments: [{ slot: 0, material: 'PLA', color: '#ff8800', grams: 12.34 }],
  total_grams: null,
  has_thumbnail: false,
};

function print(id: string, created_at: number, expires_at: number, expired_at: number | null = null): Print {
  return { id, owner: { id: 1, name: 'grace' }, filename: `${id}.gcode`, format: 'gcode', bytes: 1, created_at, expires_at, expired_at, plates: [plate], tell_me: null };
}

describe('your prints', () => {
  it('say what the slicer wrote, in the order a member checks it', () => {
    expect(facts(plate)).toEqual(['for MK4S', '0.4 mm nozzle', 'about 2 h 41 min', 'PLA, 12 g', 'sliced in PrusaSlicer 2.9.4']);
  });

  it('leave out what the file does not say, and add up the filament', () => {
    const two: PrintPlate = {
      ...plate,
      slicer: null,
      printer_model: null,
      nozzles_mm: [0.4, 0.6],
      estimated_seconds: null,
      filaments: [
        { slot: 0, material: 'PETG', color: null, grams: 3 },
        { slot: 1, material: 'PETG', color: null, grams: 4.5 },
        { slot: 2, material: 'TPU', color: null, grams: null },
      ],
    };
    expect(facts(two)).toEqual(['0.4 mm + 0.6 mm nozzle', 'PETG + TPU, 7.5 g']);
    // The slicer's own total wins over the sum.
    expect(facts({ ...two, total_grams: 40 })).toContain('PETG + TPU, 40 g');
    expect(facts({ ...two, filaments: [] })).toEqual(['0.4 mm + 0.6 mm nozzle']);
  });

  it('weigh small prints to a tenth of a gram and large ones to the gram', () => {
    expect(grams(0.96)).toBe('1.0 g');
    expect(grams(9.94)).toBe('9.9 g');
    expect(grams(10.2)).toBe('10 g');
    expect(grams(1240.4)).toBe('1,240 g');
  });

  it('say how long they wait before POP deletes them', () => {
    const now = 1_000_000 * 1000;
    const at = (s: number) => waits(print('p', 0, 1_000_000 + s), now);
    expect(at(13 * 86400 + 5)).toBe('waits 13 more days');
    expect(at(86400 + 60)).toBe('waits until tomorrow');
    expect(at(5 * 3600 - 10)).toBe('waits 5 more hours');
    expect(at(30)).toBe('waits 1 more hour');
    expect(at(0)).toBe('is being deleted');
  });

  it('list the waiting first, newest first, then the expired', () => {
    const list = [print('old', 1, 9), print('gone', 5, 6, 6), print('new', 3, 9)];
    expect(ordered(list).map((p) => p.id)).toEqual(['new', 'old', 'gone']);
  });
});
