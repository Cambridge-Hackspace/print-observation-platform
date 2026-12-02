// Which spools a print is offered (#78).
import { describe, expect, it } from 'vitest';
import { forMaterials } from './spools';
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
