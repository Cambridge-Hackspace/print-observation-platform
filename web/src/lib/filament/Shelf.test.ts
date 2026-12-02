// @vitest-environment jsdom
// The filament on the shelf (#77), drawn.
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, within } from '@testing-library/svelte';
import Shelf from './Shelf.svelte';
import type { FilamentStock } from '../generated/FilamentStock';

afterEach(cleanup);

const STOCK: FilamentStock = {
  live: true,
  colors: [
    { material: 'PETG', color: 'Blue', swatch: null, grams: 1000, spools: 1, running_low: false, bought: null },
    { material: 'PLA', color: 'Black', swatch: '#2b2b2b', grams: 2100, spools: 2, running_low: true, bought: 'space' },
    { material: 'PLA', color: 'Coral', swatch: '#ff7f50', grams: 680, spools: 1, running_low: false, bought: 'communal' },
  ],
};

describe('the shelf', () => {
  it('shows each color under its material, with its weight and what to know', () => {
    const r = render(Shelf, { stock: STOCK });
    const sections = r.getAllByRole('region');
    expect(sections.map((s) => s.getAttribute('aria-label'))).toEqual(['PETG', 'PLA']);
    const tiles = r.getAllByTestId('shelf-color');
    expect(tiles.map((t) => t.querySelector('.name')!.textContent)).toEqual(['Blue', 'Black', 'Coral']);
    expect(tiles.map((t) => t.querySelector('.grams')!.textContent)).toEqual(['1 kg', '2.1 kg', '680 g']);
    const black = tiles[1]!;
    expect(black.querySelector('.note')!.textContent).toContain('Running low · 2 spools · Bought by the space');
    expect(black.querySelector('.note')!.classList.contains('low')).toBe(true);
    expect(tiles[2]!.querySelector('.note')!.classList.contains('low')).toBe(false);
    // Each spool is drawn in its own color, and named for a screen reader.
    expect(within(black).getByRole('img', { name: 'Black PLA' }).innerHTML).toContain('#2b2b2b');
    expect(r.queryByRole('status')).toBeNull();
  });

  it('draws a spool BAM! gives no color for plainly, rather than guessing', () => {
    const r = render(Shelf, { stock: STOCK });
    const blue = r.getAllByTestId('shelf-color')[0]!;
    expect(within(blue).getByRole('img', { name: 'Blue PETG' }).innerHTML).toContain('#9aa892');
  });

  it('says when it is only as BAM! last said, and when the shelf is empty', () => {
    const r = render(Shelf, { stock: { live: false, colors: [] } });
    expect(r.getByRole('status').textContent).toContain('As BAM! last said');
    expect(r.getByText('Nothing on the shelf yet.')).toBeTruthy();
  });
});
