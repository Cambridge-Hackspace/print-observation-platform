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
  funded_at: null,
});

function pop(list: unknown[], answer: Response = new Response(JSON.stringify(req(1, 'Coral', 'Coral 1 kg', 2250)), { status: 200 })) {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      if (url === '/api/requests') return new Response(JSON.stringify(list), { status: 200 });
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
