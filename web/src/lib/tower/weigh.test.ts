// Weighing a spool back in (#79): the keypad and what is filament.
import { describe, expect, it } from 'vitest';
import { filament, MOST_GRAMS, press } from './weigh';

describe('the keypad', () => {
  it('types digits, takes one off, and drops a leading zero', () => {
    let d = '';
    for (const k of ['0', '9', '0', '5']) d = press(d, k);
    expect(d).toBe('905');
    expect(press(d, '⌫')).toBe('90');
    expect(press('', '⌫')).toBe('');
    expect(press('0', '0')).toBe('0');
    expect(press('', 'x')).toBe('');
  });
  it('never goes past the most a scale says', () => {
    expect(press('10000', '0')).toBe(String(MOST_GRAMS));
    expect(press(String(MOST_GRAMS), '1')).toBe(String(MOST_GRAMS));
    expect(press('10001', '0')).toBe('10001');
  });
});

describe('what is filament', () => {
  it('is what the scale says, or that less the empty spool on its reel', () => {
    expect(filament('', false, null)).toBeNull();
    expect(filament('655', false, null)).toBe(655);
    expect(filament('655', false, 250)).toBe(655);
    expect(filament('905', true, 250)).toBe(655);
    expect(filament('250', true, 250)).toBe(0);
    expect(filament('249', true, 250)).toBeNull();
    // On its reel, with no empty weight to take off: can't say.
    expect(filament('905', true, null)).toBeNull();
  });
});
