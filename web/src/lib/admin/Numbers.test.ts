// @vitest-environment jsdom
// Today's numbers on the desk (#88).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, waitFor } from '@testing-library/svelte';
import Numbers from './Numbers.svelte';
import { since } from './numbers';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('today’s numbers', () => {
  it('start today at midnight by this screen’s clock, and the week six days before', () => {
    const d = new Date(2026, 10, 16, 15, 42, 7);
    const s = since(d);
    expect(new Date(s.today * 1000)).toEqual(new Date(2026, 10, 16, 0, 0, 0));
    expect(new Date(s.week * 1000)).toEqual(new Date(2026, 10, 10, 0, 0, 0));
    // Across a month's start.
    expect(new Date(since(new Date(2026, 11, 2, 1)).week * 1000)).toEqual(new Date(2026, 10, 26));
  });

  it('asks POP for both, and shows each', async () => {
    const asked: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string) => {
        asked.push(url);
        return new Response(
          JSON.stringify({ today: { started: 1, needed_hand: 0, grams: 18.4 }, week: { started: 9, needed_hand: 2, grams: 1412 } }),
          { status: 200 },
        );
      }),
    );
    const now = new Date(2026, 10, 16, 15, 42, 7);
    const r = render(Numbers, { now: () => now });
    await waitFor(() => expect(r.getAllByTestId('started').map((e) => e.textContent)).toEqual(['1', '9']));
    expect(r.getAllByTestId('needed-hand').map((e) => e.textContent)).toEqual(['0', '2']);
    expect(r.getAllByTestId('filament').map((e) => e.textContent)).toEqual(['18 g', '1.4 kg']);
    expect(r.getByText('print started')).toBeTruthy();
    const s = since(now);
    expect(asked).toEqual([`/api/admin/numbers?today=${s.today}&week=${s.week}`]);
  });
});
