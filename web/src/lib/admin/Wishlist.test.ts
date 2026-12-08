// @vitest-environment jsdom
// Linking requests to the Throne wishlist (#82), against a stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import Wishlist from './Wishlist.svelte';
import { ATTRIBUTE } from '../feedback/redact';

const req = (id: number, color: string, item: string | null, goal: number | null) => ({
  id,
  material: 'PLA',
  color,
  note: '',
  asked_by: 'Grace Hopper',
  asked_at: 1764633600,
  supporters: ['Grace Hopper', 'Alan Turing'],
  mine: false,
  throne_item: item,
  goal_cents: goal,
  raised_cents: 0,
  funded_at: null as number | null,
  ordered_at: null as number | null,
  received_at: null as number | null,
});

function pop(
  list: unknown[],
  answer: Response = new Response(JSON.stringify(req(1, 'Coral', 'Coral 1 kg', 2250)), { status: 200 }),
  unmatched: unknown[] = [],
  adding = false,
) {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      if (url === '/api/requests') return new Response(JSON.stringify(list), { status: 200 });
      if (url === '/api/admin/throne/unmatched') return new Response(JSON.stringify(unmatched), { status: 200 });
      if (url === '/api/filament')
        return new Response(
          JSON.stringify({ spools: [{ id: 's-coral', name: 'PLA Coral', material: 'PLA', color: 'Coral', brand: null, bought: null, swatch: null, tare: null, grams: 680, running_low: false }], unmatched: [], live: true, error: null, adding }),
          { status: 200 },
        );
      return answer.clone();
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('requests and the wishlist', () => {
  it('links a request to its item by name, with what it costs', async () => {
    const asked = pop([req(1, 'Coral', null, null)]);
    const r = render(Wishlist);
    const row = await waitFor(() => r.getByTestId('wishlist-request'));
    expect(row.textContent).toContain('Coral PLA');
    expect(row.textContent).toContain('2 backing');
    expect(within(row).getByText('Grace Hopper').getAttribute(ATTRIBUTE)).toBe('name');
    expect(within(row).queryByRole('button', { name: 'Unlink' })).toBeNull();
    await fireEvent.input(within(row).getByLabelText('Throne item'), { target: { value: 'Coral 1 kg' } });
    await fireEvent.input(within(row).getByLabelText(/Goal/), { target: { value: '$22.50' } });
    await fireEvent.click(within(row).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Coral PLA is linked to “Coral 1 kg”.'));
    expect(asked.find((a) => a.method === 'PUT')).toEqual({ method: 'PUT', url: '/api/admin/requests/1/throne', body: { item: 'Coral 1 kg', goal_cents: 2250 } });
  });

  it('shows a link as it stands, and unlinks it', async () => {
    const asked = pop([req(1, 'Coral', 'Coral 1 kg', 2200)], new Response(JSON.stringify(req(1, 'Coral', null, null)), { status: 200 }));
    const r = render(Wishlist);
    const row = await waitFor(() => r.getByTestId('wishlist-request'));
    await waitFor(() => expect((within(row).getByLabelText('Throne item') as HTMLInputElement).value).toBe('Coral 1 kg'));
    expect((within(row).getByLabelText(/Goal/) as HTMLInputElement).value).toBe('22.00');
    await fireEvent.click(within(row).getByRole('button', { name: 'Unlink' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Coral PLA is on no wishlist item.'));
    expect(asked.find((a) => a.method === 'PUT')!.body).toEqual({ item: null, goal_cents: null });
  });

  it('won’t send a goal that isn’t money, and says what POP refused', async () => {
    const asked = pop([req(1, 'Coral', null, null)], new Response(JSON.stringify({ error: 'That Throne item is linked to the request for Mint PETG already.' }), { status: 409 }));
    const r = render(Wishlist);
    const row = await waitFor(() => r.getByTestId('wishlist-request'));
    await fireEvent.input(within(row).getByLabelText('Throne item'), { target: { value: 'Mint' } });
    await fireEvent.input(within(row).getByLabelText(/Goal/), { target: { value: 'twenty' } });
    await fireEvent.click(within(row).getByRole('button', { name: 'Save' }));
    expect(r.getByRole('alert').textContent).toContain('dollars and cents');
    expect(asked.some((a) => a.method === 'PUT')).toBe(false);
    await fireEvent.input(within(row).getByLabelText(/Goal/), { target: { value: '' } });
    await fireEvent.click(within(row).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toContain('linked to the request for Mint PETG'));
    expect(asked.find((a) => a.method === 'PUT')!.body).toEqual({ item: 'Mint', goal_cents: null });
  });
});

describe('payments that match no request (#84)', () => {
  const waiting = [
    { item_name: 'Coral PLA (1kg)', events: 3, cents: 3000, funded: true, first_at: 1764633600, last_at: 1764720000 },
    { item_name: null, events: 1, cents: 0, funded: false, first_at: 1764633600, last_at: 1764633600 },
  ];
  it('lists them by item, and links an item to the request chosen', async () => {
    const asked = pop([req(1, 'Coral', 'Polymaker Coral', 2200), req(2, 'Mint', null, null)], new Response(JSON.stringify(req(1, 'Coral', 'Coral PLA (1kg)', 2200)), { status: 200 }), waiting);
    const r = render(Wishlist);
    const rows = await waitFor(() => {
      const u = r.getAllByTestId('unmatched');
      expect(u).toHaveLength(2);
      return u;
    });
    expect(rows[0]!.textContent).toContain('Coral PLA (1kg)');
    expect(rows[0]!.textContent).toContain('3 payments · $30.00 · funded');
    // One that names no item can't be linked: shown, and kept.
    expect(rows[1]!.textContent).toContain('No item named');
    expect(within(rows[1]!).queryByRole('button', { name: 'Link' })).toBeNull();
    const link = within(rows[0]!).getByRole('button', { name: 'Link' });
    expect(link.hasAttribute('disabled')).toBe(true);
    await fireEvent.change(within(rows[0]!).getByLabelText('Its request'), { target: { value: '1' } });
    await fireEvent.click(link);
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('What came for “Coral PLA (1kg)” is Coral PLA’s now.'));
    expect(asked.find((a) => a.method === 'POST')).toEqual({
      method: 'POST',
      url: '/api/admin/throne/unmatched/link',
      body: { item_name: 'Coral PLA (1kg)', request: 1 },
    });
  });
  it('shows nothing of them when there are none', async () => {
    pop([req(1, 'Coral', null, null)]);
    const r = render(Wishlist);
    await waitFor(() => expect(r.getByTestId('wishlist-request')).toBeTruthy());
    expect(r.queryByText('Payments that match no request')).toBeNull();
  });
});

describe('from funded to on the shelf (#85)', () => {
  it('marks a funded request ordered', async () => {
    const asked = pop([{ ...req(1, 'Coral', 'Coral 1 kg', 2200), funded_at: 5 }], new Response(JSON.stringify({ ...req(1, 'Coral', 'Coral 1 kg', 2200), funded_at: 5, ordered_at: 6 }), { status: 200 }));
    const r = render(Wishlist);
    const state = await waitFor(() => r.getByTestId('request-state'));
    expect(state.textContent).toContain('Fully chipped in');
    await fireEvent.click(within(state).getByRole('button', { name: 'Ordered' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Coral PLA is ordered.'));
    expect(asked.find((a) => a.method === 'POST')).toEqual({ method: 'POST', url: '/api/admin/requests/1/ordered', body: {} });
  });

  it('marks an ordered one received, as a spool on the shelf, with grams when added to one', async () => {
    const ordered = { ...req(1, 'Coral', 'Coral 1 kg', 2200), funded_at: 5, ordered_at: 6 };
    const asked = pop([ordered], new Response(JSON.stringify({ ...ordered, received_at: 7 }), { status: 200 }));
    const r = render(Wishlist);
    const state = await waitFor(() => r.getByTestId('request-state'));
    const button = within(state).getByRole('button', { name: 'Received' });
    expect(button.hasAttribute('disabled')).toBe(true);
    await waitFor(() => expect(within(state).getAllByRole('option')).toHaveLength(2));
    await fireEvent.change(within(state).getByLabelText('Came as'), { target: { value: 's-coral' } });
    await fireEvent.input(within(state).getByLabelText(/Grams/), { target: { value: 'lots' } });
    await fireEvent.click(button);
    expect(r.getByRole('alert').textContent).toContain('whole number');
    expect(asked.some((a) => a.method === 'POST')).toBe(false);
    await fireEvent.input(within(state).getByLabelText(/Grams/), { target: { value: '1000' } });
    await fireEvent.click(button);
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Coral PLA is on the shelf. Everyone who asked for it is told.'));
    expect(asked.find((a) => a.method === 'POST')).toEqual({ method: 'POST', url: '/api/admin/requests/1/received', body: { spool: 's-coral', grams: 1000 } });
  });

  it('sends a new spool without grams, and says when it is on the shelf', async () => {
    const ordered = { ...req(1, 'Coral', 'Coral 1 kg', 2200), funded_at: 5, ordered_at: 6 };
    const asked = pop([ordered], new Response(JSON.stringify({ ...ordered, received_at: 7 }), { status: 200 }));
    const r = render(Wishlist);
    const state = await waitFor(() => r.getByTestId('request-state'));
    await waitFor(() => expect(within(state).getAllByRole('option')).toHaveLength(2));
    await fireEvent.change(within(state).getByLabelText('Came as'), { target: { value: 's-coral' } });
    await fireEvent.click(within(state).getByRole('button', { name: 'Received' }));
    await waitFor(() => expect(asked.some((a) => a.method === 'POST')).toBe(true));
    expect(asked.find((a) => a.method === 'POST')!.body).toEqual({ spool: 's-coral' });
    cleanup();
    pop([{ ...ordered, received_at: 7 }]);
    const s = render(Wishlist);
    expect((await waitFor(() => s.getByTestId('request-state'))).textContent).toBe('On the shelf');
  });

  it('marks one received as a new spool POP adds to BAM!, named for the request', async () => {
    const ordered = { ...req(1, 'Teal', 'Teal 1 kg', 2200), funded_at: 5, ordered_at: 6 };
    const asked = pop([ordered], new Response(JSON.stringify({ ...ordered, received_at: 7 }), { status: 200 }), [], true);
    const r = render(Wishlist);
    const state = await waitFor(() => r.getByTestId('request-state'));
    await waitFor(() => expect(within(state).getAllByRole('option')).toHaveLength(3));
    expect(r.queryByTestId('adding-off')).toBeNull();
    await fireEvent.change(within(state).getByLabelText('Came as'), { target: { value: 'new' } });
    expect((within(state).getByLabelText('Name in BAM!') as HTMLInputElement).value).toBe('PLA Teal');
    await fireEvent.click(within(state).getByRole('button', { name: 'Received' }));
    expect(r.getByRole('alert').textContent).toContain('grams on the spool');
    expect(asked.some((a) => a.method === 'POST')).toBe(false);
    await fireEvent.input(within(state).getByLabelText('Name in BAM!'), { target: { value: 'PLA Teal 1' } });
    await fireEvent.input(within(state).getByLabelText('Grams'), { target: { value: '1000' } });
    await fireEvent.input(within(state).getByLabelText('Swatch'), { target: { value: '#008080' } });
    await fireEvent.click(within(state).getByRole('button', { name: 'Received' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Teal PLA is on the shelf. Everyone who asked for it is told.'));
    expect(asked.find((a) => a.method === 'POST')).toEqual({
      method: 'POST',
      url: '/api/admin/requests/1/received',
      body: { new: { name: 'PLA Teal 1', brand: null, bought: 'communal', swatch: '#008080', tare: null, grams: 1000 } },
    });
  });

  it('offers no new spool while POP may not add one, and says why', async () => {
    const ordered = { ...req(1, 'Teal', 'Teal 1 kg', 2200), funded_at: 5, ordered_at: 6 };
    pop([ordered]);
    const r = render(Wishlist);
    const state = await waitFor(() => r.getByTestId('request-state'));
    await waitFor(() => expect(within(state).getAllByRole('option')).toHaveLength(2));
    expect(within(state).queryByRole('option', { name: /new spool/ })).toBeNull();
    expect(r.getByTestId('adding-off').textContent).toContain('add_spools');
    expect(r.queryByTestId('add-spool')).toBeNull();
  });

  it('adds a spool that came without a request', async () => {
    const asked = pop([], new Response(JSON.stringify({ id: 's-new', name: 'PLA Black 3', grams: 1000 }), { status: 201 }), [], true);
    const r = render(Wishlist);
    const form = await waitFor(() => r.getByTestId('add-spool'));
    await fireEvent.input(within(form).getByLabelText('Material'), { target: { value: 'PLA' } });
    await fireEvent.input(within(form).getByLabelText('Color'), { target: { value: 'Black' } });
    await fireEvent.input(within(form).getByLabelText('Name in BAM!'), { target: { value: 'PLA Black 3' } });
    await fireEvent.input(within(form).getByLabelText('Grams'), { target: { value: '1000' } });
    await fireEvent.input(within(form).getByLabelText('Empty, g'), { target: { value: '250' } });
    await fireEvent.click(within(form).getByRole('button', { name: 'Add the spool' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('PLA Black 3 is in BAM!, 1000 g.'));
    expect(asked.find((a) => a.method === 'POST')).toEqual({
      method: 'POST',
      url: '/api/admin/filament/spools',
      body: { material: 'PLA', color: 'Black', spool: { name: 'PLA Black 3', brand: null, bought: 'space', swatch: null, tare: 250, grams: 1000 } },
    });
  });

  it('offers nothing to do for one not yet chipped in', async () => {
    pop([req(1, 'Coral', 'Coral 1 kg', 2200)]);
    const r = render(Wishlist);
    await waitFor(() => expect(r.getByTestId('wishlist-request')).toBeTruthy());
    expect(r.queryByTestId('request-state')).toBeNull();
  });
});
