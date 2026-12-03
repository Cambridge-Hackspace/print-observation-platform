// @vitest-environment jsdom
// "Not enough filament" (#54): chipping in for more, against a stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import NotEnough from './NotEnough.svelte';

const SHORT = { spool: 's-butter', material: 'PLA', color: 'Butter', needed: 212, left: 140 };

function pop(spools: unknown[], wishlist: string | null = 'https://throne.com/space') {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      if (url === '/api/filament') return new Response(JSON.stringify({ spools, unweighed: [], live: true, error: null }), { status: 200 });
      if (url === '/api/wishlist') return new Response(JSON.stringify({ url: wishlist }), { status: 200 });
      return new Response('{}', { status: 201 });
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const props = { job: 'lamp_shade', printer: 'Voron 2.4', short: SHORT, onuse: vi.fn(), onpick: vi.fn(), onclose: vi.fn() };

describe('not enough filament', () => {
  it('says what the print needs and the spool has, in round 6’s words', async () => {
    pop([]);
    const r = render(NotEnough, props);
    expect(r.getByRole('heading').textContent).toBe('lamp_shade needs about 212 g. The spool on the Voron 2.4 has about 140 g.');
    await waitFor(() => expect(r.getByTestId('none-enough').textContent).toBe('No spool of PLA on the shelf has enough.'));
  });

  it('chips in for more of that color, and shows the wishlist to do it on', async () => {
    const asked = pop([]);
    const r = render(NotEnough, props);
    const chip = r.getByRole('button', { name: 'Chip in' });
    await fireEvent.click(chip);
    await waitFor(() => expect(r.getByRole('status').textContent).toContain('You’ve asked for more Butter PLA.'));
    expect(asked.find((a) => a.method === 'POST')).toEqual({ method: 'POST', url: '/api/requests', body: { material: 'PLA', color: 'Butter' } });
    await waitFor(() => expect(within(r.getByRole('status')).getByRole('img').getAttribute('data-text')).toBe('https://throne.com/space'));
    // Once.
    expect(chip.hasAttribute('disabled')).toBe(true);
  });

  it('says why asking for more didn’t work', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string) =>
        url === '/api/filament'
          ? new Response(JSON.stringify({ spools: [], unweighed: [], live: true, error: null }), { status: 200 })
          : new Response(JSON.stringify({ error: 'sign in first' }), { status: 401 }),
      ),
    );
    const r = render(NotEnough, props);
    await fireEvent.click(r.getByRole('button', { name: 'Chip in' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toBe('sign in first'));
    expect(r.getByRole('button', { name: 'Chip in' }).hasAttribute('disabled')).toBe(false);
  });
});
