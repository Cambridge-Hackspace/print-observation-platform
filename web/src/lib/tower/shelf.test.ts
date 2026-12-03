// When a request was made, as the tower says it (#57).
import { describe, expect, it } from 'vitest';
import { since } from './shelf';

const NOW = new Date(2026, 11, 3, 15, 0);
const at = (y: number, m: number, d: number, h = 12) => new Date(y, m, d, h).getTime() / 1000;

describe('since', () => {
  it('says it by the day, as people do', () => {
    expect(since(at(2026, 11, 3, 1), NOW)).toBe('today');
    expect(since(at(2026, 11, 2, 23), NOW)).toBe('yesterday');
    expect(since(at(2026, 10, 30), NOW)).toBe('3 days ago');
    expect(since(at(2026, 10, 27), NOW)).toBe('6 days ago');
    expect(since(at(2026, 10, 26), NOW)).toBe('last week');
    expect(since(at(2026, 10, 19), NOW)).toBe('2 weeks ago');
    expect(since(at(2026, 10, 1), NOW)).toBe('in November');
    // A clock a little behind is still today.
    expect(since(at(2026, 11, 4), NOW)).toBe('today');
  });
});
