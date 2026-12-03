// @vitest-environment jsdom
// "Members are asking for" at the tower (#57), against a stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import ShelfRequests from './ShelfRequests.svelte';
import { ATTRIBUTE } from '../feedback/redact';

const NOW = new Date(2026, 11, 3, 15, 0);
const req = (id: number, color: string, more: object = {}) => ({
  id,
  material: 'PLA',
  color,
  note: '',
  asked_by: 'Grace Hopper',
  asked_at: new Date(2026, 10, 30, 12).getTime() / 1000,
  supporters: ['Grace Hopper', 'Alan Turing', 'Ada Lovelace', 'Jo Lee'],
  mine: false,
  throne_item: null as string | null,
  goal_cents: null as number | null,
  raised_cents: 0,
  funded_at: null as number | null,
  ordered_at: null as number | null,
  received_at: null as number | null,
  ...more,
});

function pop(list: unknown[], wishlist: string | null = 'https://throne.com/cambridgehackspace') {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      if (url === '/api/requests' && method === 'GET') return new Response(JSON.stringify(list), { status: 200 });
      if (url === '/api/wishlist') return new Response(JSON.stringify({ url: wishlist }), { status: 200 });
      return new Response(JSON.stringify(list[0] ?? {}), { status: method === 'POST' && url === '/api/requests' ? 201 : 200 });
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('members are asking for, at the tower', () => {
  it('shows what is asked for and chipped in, not what came, with the wishlist to chip in on', async () => {
    pop([
      req(1, 'Butter', { throne_item: 'Butter PLA', goal_cents: 2200, raised_cents: 1800 }),
      req(2, 'Copper', { received_at: 5 }),
      req(3, 'Black ASA', { supporters: ['Priya Shah'], asked_at: new Date(2026, 11, 3, 9).getTime() / 1000 }),
    ]);
    const r = render(ShelfRequests, { signedIn: false, now: NOW });
    const tiles = await waitFor(() => {
      const t = r.getAllByTestId('shelf-request');
      expect(t).toHaveLength(2);
      return t;
    });
    expect(tiles[0]!.textContent).toContain('Butter PLA');
    const who = within(tiles[0]!).getByText('Grace, Alan and 2 others');
    expect(who.getAttribute(ATTRIBUTE)).toBe('name');
    expect(tiles[0]!.textContent).toContain('3 days ago');
    expect(tiles[0]!.textContent).toContain('$18.00 of $22.00 chipped in');
    expect(within(tiles[0]!).getByRole('progressbar').getAttribute('aria-valuenow')).toBe('82');
    expect(tiles[1]!.textContent).toContain('Priya, today');
    expect(within(tiles[1]!).queryByRole('progressbar')).toBeNull();
    // Signed out: nothing to press, and how to begin.
    expect(r.queryByRole('button', { name: 'Me too' })).toBeNull();
    expect(r.getByText('Tap your card to ask for a color, or to back one.')).toBeTruthy();
    const qr = await waitFor(() => within(r.getByTestId('wishlist')).getByRole('img'));
    expect(qr.getAttribute('data-text')).toBe('https://throne.com/cambridgehackspace');
  });

  it('shows no wishlist where POP knows of none', async () => {
    pop([req(1, 'Butter')], null);
    const r = render(ShelfRequests, { signedIn: false, now: NOW });
    await waitFor(() => expect(r.getAllByTestId('shelf-request')).toHaveLength(1));
    expect(r.queryByTestId('wishlist')).toBeNull();
  });

  it('lets a member signed in back one, and says which they asked for', async () => {
    const asked = pop([req(1, 'Butter'), req(2, 'Mint', { mine: true })]);
    const r = render(ShelfRequests, { signedIn: true, now: NOW });
    const tiles = await waitFor(() => {
      const t = r.getAllByTestId('shelf-request');
      expect(t).toHaveLength(2);
      return t;
    });
    expect(tiles[1]!.textContent).toContain('You asked');
    await fireEvent.click(within(tiles[0]!).getByRole('button', { name: 'Me too' }));
    await waitFor(() => expect(asked.some((a) => a.method === 'POST' && a.url === '/api/requests/1/support')).toBe(true));
  });

  it('asks for a color on the tower’s keyboard, offering the shelf’s materials first', async () => {
    const asked = pop([]);
    const r = render(ShelfRequests, { signedIn: true, materials: ['PETG'], now: NOW });
    await waitFor(() => expect(r.getByText('No one has asked for a color yet.')).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Ask for a color' }));
    const ask = r.getByTestId('kiosk-ask');
    const materials = within(ask).getAllByRole('radio');
    expect(materials.map((m) => m.textContent)).toEqual(['PETG', 'PLA', 'ABS', 'ASA', 'TPU']);
    await fireEvent.click(materials[0]!);
    expect(within(ask).getByRole('button', { name: /^Ask for/ }).hasAttribute('disabled')).toBe(true);
    for (const k of 'mint') await fireEvent.click(within(ask).getByRole('button', { name: k }));
    await fireEvent.click(within(ask).getByRole('button', { name: 'Ask for mint' }));
    await waitFor(() => expect(asked.find((a) => a.method === 'POST')?.body).toEqual({ material: 'PETG', color: 'mint' }));
    await waitFor(() => expect(r.queryByTestId('kiosk-ask')).toBeNull());
  });
});
