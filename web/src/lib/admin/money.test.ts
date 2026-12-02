// Money on the desk (#82).
import { describe, expect, it } from 'vitest';
import { centsFrom, dollarsOf } from './money';

describe('money', () => {
  it('reads dollars and cents as typed', () => {
    expect(centsFrom('')).toBeNull();
    expect(centsFrom('  ')).toBeNull();
    expect(centsFrom('22')).toBe(2200);
    expect(centsFrom('22.5')).toBe(2250);
    expect(centsFrom('22.05')).toBe(2205);
    expect(centsFrom(' $1,022.50 ')).toBe(102250);
    expect(centsFrom('0.01')).toBe(1);
    for (const not of ['22.505', 'twenty', '-5', '22.', '.5', '1e3']) expect(centsFrom(not), not).toBeUndefined();
  });
  it('writes them back', () => {
    expect(dollarsOf(2200)).toBe('22.00');
    expect(dollarsOf(2205)).toBe('22.05');
    expect(dollarsOf(5)).toBe('0.05');
    expect(centsFrom(dollarsOf(102250))).toBe(102250);
  });
});
