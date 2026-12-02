// Colors members ask for (#81): who backs them, and what is offered.
import { describe, expect, it } from 'vitest';
import { backers, materialsToOffer } from './asking';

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
