// A new spool as typed (#259): what is sent, and what is refused before
// BAM! is asked.
import { describe, expect, it } from 'vitest';
import { newSpool } from './spools';

const typed = { name: ' PLA Teal 1 ', brand: '', grams: '1000', swatch: '', tare: '' };

describe('a new spool as typed', () => {
  it('is sent trimmed, with what is left empty as none', () => {
    expect(newSpool(typed, 'communal')).toEqual({ name: 'PLA Teal 1', brand: null, bought: 'communal', swatch: null, tare: null, grams: 1000 });
    expect(newSpool({ ...typed, brand: ' Polymaker ', swatch: '#00AA80', tare: '250' }, 'space')).toEqual({
      name: 'PLA Teal 1',
      brand: 'Polymaker',
      bought: 'space',
      swatch: '#00aa80',
      tare: 250,
      grams: 1000,
    });
  });

  it('is refused, saying what to fix, when it cannot be a spool', () => {
    for (const [why, f] of [
      ['no name', { ...typed, name: '  ' }],
      ['no grams', { ...typed, grams: '' }],
      ['none on it', { ...typed, grams: '0' }],
      ['more than a spool holds', { ...typed, grams: '10001' }],
      ['grams in words', { ...typed, grams: 'a kilo' }],
      ['a tare in words', { ...typed, tare: 'light' }],
      ['a tare over a spool', { ...typed, tare: '10001' }],
      ['a swatch that is no color', { ...typed, swatch: 'teal' }],
      ['a short swatch', { ...typed, swatch: '#0a8' }],
    ] as const) {
      expect(typeof newSpool(f, 'space'), why).toBe('string');
    }
    expect(newSpool({ ...typed, grams: '10000' }, 'space')).not.toBeTypeOf('string');
    expect(newSpool({ ...typed, grams: '1' }, 'space')).not.toBeTypeOf('string');
  });
});
