// The filament on the shelf (#77): how it is weighed, named and grouped.
import { describe, expect, it } from 'vitest';
import { colorName, fullness, groups, note, weight } from './stock';
import type { StockColor } from '../generated/StockColor';

const c = (material: string | null, color: string | null, more: Partial<StockColor> = {}): StockColor => ({
  material,
  color,
  swatch: null,
  grams: 500,
  spools: 1,
  running_low: false,
  bought: null,
  ...more,
});

describe('the shelf', () => {
  it('weighs in grams, and in kilograms from one on', () => {
    expect(weight(0)).toBe('0 g');
    expect(weight(140)).toBe('140 g');
    expect(weight(999.6)).toBe('1000 g');
    expect(weight(1000)).toBe('1 kg');
    expect(weight(2149)).toBe('2.1 kg');
    expect(weight(2150)).toBe('2.2 kg');
    expect(weight(12000)).toBe('12 kg');
  });

  it('draws a bar against one full spool, never past it', () => {
    expect(fullness(c('PLA', 'Black', { grams: 0 }))).toBe(0);
    expect(fullness(c('PLA', 'Black', { grams: 250 }))).toBe(0.25);
    expect(fullness(c('PLA', 'Black', { grams: 2100 }))).toBe(1);
  });

  it('says what it is running low on first, then who paid, then how many spools', () => {
    expect(note(c('PLA', 'Black'))).toEqual({ text: '', tone: 'plain' });
    expect(note(c('PLA', 'Black', { bought: 'space', spools: 2 }))).toEqual({ text: '2 spools · Bought by the space', tone: 'plain' });
    expect(note(c('PLA', 'Coral', { bought: 'communal' }))).toEqual({ text: 'Bought together', tone: 'plain' });
    expect(note(c('PLA', 'Butter', { running_low: true, bought: 'space' }))).toEqual({
      text: 'Running low · Bought by the space',
      tone: 'low',
    });
    expect(colorName(c('PLA', null))).toBe('Color not given');
  });

  it('groups by material as the server ordered it, however a spool spells it, with those that name none last', () => {
    const g = groups({
      live: true,
      colors: [c(null, 'Red'), c('PETG', 'Blue'), c('PLA', 'Black'), c('pla', 'Coral')],
    });
    expect(g.map((x) => [x.material, x.colors.map(colorName)])).toEqual([
      ['PETG', ['Blue']],
      ['PLA', ['Black', 'Coral']],
      ['Other', ['Red']],
    ]);
    expect(groups({ live: true, colors: [] })).toEqual([]);
  });
});
