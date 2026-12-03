// @vitest-environment jsdom
// "Members are asking for" (#81), against a stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import Requests from './Requests.svelte';
import { ATTRIBUTE } from '../feedback/redact';

const req = (id: number, color: string, supporters: string[], mine: boolean, note = '') => ({
  id,
  material: 'PLA',
  color,
  note,
  asked_by: supporters[0]!,
  asked_at: 1764633600,
  supporters,
  mine,
  throne_item: null as string | null,
  goal_cents: null as number | null,
  raised_cents: 0,
  funded_at: null as number | null,
  ordered_at: null as number | null,
  received_at: null as number | null,
});

function pop(list: unknown[]) {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      if (url === '/api/requests' && method === 'GET') return new Response(JSON.stringify(list), { status: 200 });
      if (method === 'POST' && url === '/api/requests') return new Response(JSON.stringify(list[0] ?? {}), { status: 201 });
      return new Response(JSON.stringify({}), { status: 200 });
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('members are asking for', () => {
  it('lists each request with who backs it, inside sensitive, and lets a member back it', async () => {
    const asked = pop([req(2, 'Butter', ['Grace Hopper', 'Alan Turing', 'Ada Lovelace', 'Jo Lee'], false, 'For keycaps'), req(1, 'Mint', ['Alan Turing'], true)]);
    const r = render(Requests, { signedIn: true, onsignin: vi.fn() });
    const items = await waitFor(() => {
      const i = r.getAllByTestId('request');
      expect(i).toHaveLength(2);
      return i;
    });
    expect(items[0]!.textContent).toContain('Butter PLA');
    expect(items[0]!.textContent).toContain('For keycaps');
    const names = within(items[0]!).getByText('Grace, Alan and 2 others');
    // Marked, so a feedback screenshot never shows who (#96).
    expect(names.getAttribute(ATTRIBUTE)).toBe('name');
    // Not theirs: they can back it.
    await fireEvent.click(within(items[0]!).getByRole('button', { name: 'Me too' }));
    await waitFor(() => expect(asked.some((a) => a.method === 'POST' && a.url === '/api/requests/2/support')).toBe(true));
    // Theirs alone: they withdraw it.
    await fireEvent.click(within(items[1]!).getByRole('button', { name: 'Withdraw' }));
    await waitFor(() => expect(asked.some((a) => a.method === 'DELETE' && a.url === '/api/requests/1')).toBe(true));
  });

  it('says which requests are on the space’s wishlist (#82)', async () => {
    pop([
      { ...req(4, 'Coral', ['Grace Hopper'], false), throne_item: 'Polymaker Coral PLA 1 kg', goal_cents: 2200, raised_cents: 1800 },
      req(5, 'Mint', ['Alan Turing'], false),
      { ...req(6, 'Gold', ['Jo Lee'], false), throne_item: 'Silk Gold', funded_at: 1764633600, raised_cents: 2600 },
    ]);
    const r = render(Requests, { signedIn: false, onsignin: vi.fn() });
    const items = await waitFor(() => {
      const i = r.getAllByTestId('request');
      expect(i).toHaveLength(3);
      return i;
    });
    expect(within(items[0]!).getByTestId('on-wishlist').textContent).toBe('$18.00 of $22.00 chipped in');
    expect(within(items[0]!).getByRole('progressbar').getAttribute('aria-valuenow')).toBe('82');
    expect(within(items[2]!).getByTestId('on-wishlist').textContent).toBe('Fully chipped in');
    expect(within(items[1]!).queryByTestId('on-wishlist')).toBeNull();
  });

  it('lets a member stop backing one they didn’t ask for', async () => {
    const asked = pop([req(3, 'Coral', ['Grace Hopper', 'Alan Turing'], true)]);
    const r = render(Requests, { signedIn: true, onsignin: vi.fn() });
    const b = await waitFor(() => r.getByRole('button', { name: 'You want it too' }));
    expect(b.getAttribute('aria-pressed')).toBe('true');
    await fireEvent.click(b);
    await waitFor(() => expect(asked.some((a) => a.method === 'DELETE' && a.url === '/api/requests/3/support')).toBe(true));
  });

  it('asks for a color, offering the shelf’s materials first', async () => {
    const asked = pop([]);
    const r = render(Requests, { signedIn: true, materials: ['PETG'], onsignin: vi.fn() });
    await waitFor(() => expect(r.getByText('No one has asked for a color yet.')).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Ask for a color' }));
    const form = r.getByTestId('ask');
    const options = [...form.querySelectorAll('option')].map((o) => o.textContent);
    expect(options).toEqual(['PETG', 'PLA', 'ABS', 'ASA', 'TPU']);
    expect(within(form).getByRole('button', { name: 'Ask' }).hasAttribute('disabled')).toBe(true);
    await fireEvent.change(within(form).getByLabelText('Material'), { target: { value: 'PLA' } });
    await fireEvent.input(within(form).getByLabelText('Color'), { target: { value: 'Silk copper' } });
    await fireEvent.input(within(form).getByLabelText(/Note/), { target: { value: 'For lamps' } });
    await fireEvent.submit(form);
    await waitFor(() => expect(asked.find((a) => a.method === 'POST')?.body).toEqual({ material: 'PLA', color: 'Silk copper', note: 'For lamps' }));
    await waitFor(() => expect(r.queryByTestId('ask')).toBeNull());
  });

  it('asks someone signed out to sign in, and offers them nothing to press', async () => {
    pop([req(1, 'Mint', ['Alan Turing'], false)]);
    const onsignin = vi.fn();
    const r = render(Requests, { signedIn: false, onsignin });
    await waitFor(() => expect(r.getAllByTestId('request')).toHaveLength(1));
    expect(r.queryByRole('button', { name: 'Me too' })).toBeNull();
    expect(r.queryByRole('button', { name: 'Ask for a color' })).toBeNull();
    await fireEvent.click(r.getByRole('button', { name: 'Sign in to ask for a color' }));
    expect(onsignin).toHaveBeenCalledOnce();
  });
});
