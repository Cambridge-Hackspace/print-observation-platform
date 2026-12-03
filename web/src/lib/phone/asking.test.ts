// Colors members ask for (#81): who backs them, and what is offered.
import { describe, expect, it } from 'vitest';
import { backers, dollars, funding, materialsToOffer } from './asking';

describe('who backs a request', () => {
  it('is said by first name, the asker first, and counted past two', () => {
    expect(backers([])).toBe('No one');
    expect(backers(['Grace Hopper'])).toBe('Grace');
    expect(backers(['Grace Hopper', ' Alan  Turing'])).toBe('Grace and Alan');
    expect(backers(['Grace Hopper', 'Alan Turing', 'Ada Lovelace'])).toBe('Grace, Alan and Ada');
    expect(backers(['Grace Hopper', 'Alan Turing', 'Ada Lovelace', 'Jo'])).toBe('Grace, Alan and 2 others');
  });
});

describe('the materials offered', () => {
  it('are the shelf’s first, then the usual ones it lacks, each once however spelled', () => {
    expect(materialsToOffer(['PETG', 'pla', 'Nylon'])).toEqual(['PETG', 'pla', 'Nylon', 'ABS', 'ASA', 'TPU']);
    expect(materialsToOffer([])).toEqual(['PLA', 'PETG', 'ABS', 'ASA', 'TPU']);
  });
});

describe('what is chipped in', () => {
  const r = (raised: number, goal: number | null, funded: number | null = null) => ({ raised_cents: raised, goal_cents: goal, funded_at: funded });
  it('is said against the goal, or as fully chipped in once Throne says so', () => {
    expect(funding(r(1800, 2200))).toEqual({ words: '$18.00 of $22.00 chipped in', fraction: 1800 / 2200 });
    expect(funding(r(0, 2200))).toEqual({ words: '$0.00 of $22.00 chipped in', fraction: 0 });
    // Chipped in past the goal: a full bar, never more.
    expect(funding(r(2500, 2200)).fraction).toBe(1);
    expect(funding(r(2200, 2200, 1764633600))).toEqual({ words: 'Fully chipped in', fraction: 1 });
    expect(funding(r(500, null))).toEqual({ words: '$5.00 chipped in', fraction: null });
    expect(funding(r(0, null))).toEqual({ words: 'On the space’s wishlist', fraction: null });
    // Then where it is (#85).
    expect(funding({ ...r(2200, 2200, 1), ordered_at: 2, received_at: null })).toEqual({ words: 'Ordered', fraction: null });
    expect(funding({ ...r(2200, 2200, 1), ordered_at: 2, received_at: 3 })).toEqual({ words: 'On the shelf', fraction: null });
  });
  it('writes cents as dollars', () => {
    expect(dollars(5)).toBe('$0.05');
    expect(dollars(1099)).toBe('$10.99');
  });
});
