// Which spools a print is offered (#78).
import { describe, expect, it } from 'vitest';
import { enoughFor, forMaterials } from './spools';
import type { Spool } from '../generated/Spool';

const s = (id: string, material: string | null): Spool => ({
  id,
  name: id,
  material,
  color: null,
  brand: null,
  bought: null,
  swatch: null,
  tare: null,
  grams: 100,
  running_low: false,
});
const SHELF = [s('pla', 'PLA'), s('pla2', ' pla '), s('petg', 'PETG'), s('none', null)];

describe('the spools offered', () => {
  it('are those of the print’s material, however spelled, and those that don’t say', () => {
    expect(forMaterials(SHELF, ['PLA']).map((x) => x.id)).toEqual(['pla', 'pla2', 'none']);
    expect(forMaterials(SHELF, [' petg']).map((x) => x.id)).toEqual(['petg', 'none']);
  });
  it('are every spool for a print that doesn’t say', () => {
    expect(forMaterials(SHELF, []).map((x) => x.id)).toEqual(['pla', 'pla2', 'petg', 'none']);
    expect(forMaterials(SHELF, ['  ']).map((x) => x.id)).toEqual(['pla', 'pla2', 'petg', 'none']);
  });
  it('are only those that don’t say, for a print of two materials, as the server allows one spool', () => {
    expect(forMaterials(SHELF, ['PLA', 'PETG']).map((x) => x.id)).toEqual(['none']);
  });
});

describe('the spools that have enough (#54)', () => {
  const g = (id: string, material: string | null, color: string, grams: number): Spool => ({ ...s(id, material), color, grams });
  const SPOOLS = [
    g('short', 'PLA', 'Butter', 140),
    g('black', 'PLA', 'Black', 950),
    g('butter2', 'pla ', ' butter', 400),
    g('mint', 'PETG', 'Mint', 1000),
    g('thin', 'PLA', 'Sage', 211),
    g('exact', 'PLA', 'Sage', 212),
    g('any', null, 'Gray', 300),
  ];
  it('are of its material, not the short one, with at least what it needs, its color first then the fullest', () => {
    const short = { spool: 'short', material: 'PLA', color: 'Butter', needed: 212 };
    expect(enoughFor(SPOOLS, short).map((x) => x.id)).toEqual(['butter2', 'black', 'any', 'exact']);
  });
  it('are never the short spool, even where the shelf, as last read, says it has enough', () => {
    // BAM! said 140 g were left; the shelf POP read before then said 300.
    const stale = [g('short', 'PLA', 'Butter', 300), g('black', 'PLA', 'Black', 950)];
    const short = { spool: 'short', material: 'PLA', color: 'Butter', needed: 212 };
    expect(enoughFor(stale, short).map((x) => x.id)).toEqual(['black']);
  });
  it('are any material’s for a spool that didn’t say its own', () => {

    const short = { spool: 'short', material: null, color: null, needed: 900 };
    expect(enoughFor(SPOOLS, short).map((x) => x.id)).toEqual(['mint', 'black']);
  });
});
