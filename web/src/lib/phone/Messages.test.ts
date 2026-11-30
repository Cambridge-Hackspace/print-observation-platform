// @vitest-environment jsdom
// Messages about your own prints, in the You tab (#70).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import Messages from './Messages.svelte';
import type { MyMessages } from '../generated/MyMessages';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const KINDS = [
  { kind: 'print.done', label: 'Your print is done', wanted: true },
  { kind: 'print.needs_hand', label: 'Your print needs a hand', wanted: true },
  { kind: 'queue.your_turn', label: 'It’s your turn on a printer', wanted: true },
];

/** A POP whose messages go `via`, recording what is asked of it. */
function pop(start: MyMessages) {
  let mine = start;
  const asked: { method: string; url: string; body?: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      const body = init.body ? JSON.parse(String(init.body)) : undefined;
      asked.push({ method, url, body });
      const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
      if (url === '/api/me/messages') return json(mine);
      if (url === '/api/me/messages/email' && method === 'PUT') {
        if (body.address === 'taken@example.org') return json({ error: 'POP sent you a link a moment ago.' }, 429);
        mine = { ...mine, email: { address: body.address, confirmed: false } };
        return new Response(null, { status: 202 });
      }
      if (url === '/api/me/messages/email' && method === 'DELETE') {
        mine = { ...mine, email: null };
        return new Response(null, { status: 204 });
      }
      const m = /^\/api\/me\/messages\/kinds\/(.+)$/.exec(url);
      if (m && method === 'PUT') {
        mine = { ...mine, kinds: mine.kinds.map((k) => (k.kind === decodeURIComponent(m[1]!) ? { ...k, wanted: body.wanted } : k)) };
        return new Response(null, { status: 204 });
      }
      return json({ error: 'no such route' }, 404);
    }),
  );
  return asked;
}

describe('messages about your prints', () => {
  it('says CS:S sends them, and asks for no address', async () => {
    pop({ via: 'relay', relay: 'CS:S', email: null, kinds: [] });
    const r = render(Messages);
    await waitFor(() => expect(r.getByTestId('messages').textContent).toContain('CS:S sends them'));
    expect(r.getByTestId('messages').textContent).toContain('Choose where and which in CS:S.');
    expect(r.queryByLabelText('Your email address')).toBeNull();
  });

  it('shows nothing when POP sends no messages', async () => {
    const asked = pop({ via: 'none', relay: null, email: null, kinds: [] });
    const r = render(Messages);
    await waitFor(() => expect(asked).toHaveLength(1));
    // Its answer read, still nothing.
    await new Promise((ok) => setTimeout(ok, 20));
    expect(r.queryByTestId('messages')).toBeNull();
  });

  it('takes an address, says to open the link, and chooses which kinds', async () => {
    const asked = pop({ via: 'email', relay: null, email: null, kinds: KINDS });
    const r = render(Messages);
    const input = await waitFor(() => r.getByLabelText('Your email address'));
    // No choices before there's an address.
    expect(r.queryByRole('checkbox')).toBeNull();
    await fireEvent.input(input, { target: { value: ' grace@example.org ' } });
    await fireEvent.submit(input.closest('form')!);
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Sent a link to grace@example.org.'));
    expect(asked.find((a) => a.method === 'PUT')?.body).toEqual({ address: 'grace@example.org' });
    await waitFor(() => expect(r.getByTestId('email-state').textContent).toContain('Open the link POP sent to grace@example.org'));
    // Marked, so a feedback screenshot never shows it.
    expect(r.getByTestId('email-state').querySelector('[data-sensitive="email"]')?.textContent).toBe('grace@example.org');
    await fireEvent.click(r.getByLabelText('Your print needs a hand'));
    await waitFor(() => expect((r.getByLabelText('Your print needs a hand') as HTMLInputElement).checked).toBe(false));
    expect(asked.filter((a) => a.url.startsWith('/api/me/messages/kinds/'))).toEqual([
      { method: 'PUT', url: '/api/me/messages/kinds/print.needs_hand', body: { wanted: false } },
    ]);
    // And forgets it.
    await fireEvent.click(r.getByRole('button', { name: 'Forget my address' }));
    await waitFor(() => expect(r.queryByTestId('email-state')).toBeNull());
    expect(asked.some((a) => a.method === 'DELETE' && a.url === '/api/me/messages/email')).toBe(true);
    expect((r.getByLabelText('Your email address') as HTMLInputElement).value).toBe('');
  });

  it('says when an address is confirmed, and what went wrong when POP refuses', async () => {
    pop({ via: 'email', relay: null, email: { address: 'grace@example.org', confirmed: true }, kinds: KINDS });
    const r = render(Messages);
    await waitFor(() => expect(r.getByTestId('email-state').textContent).toBe('POP emails grace@example.org.'));
    expect(r.getByRole('button', { name: 'Change' })).toBeTruthy();
    await fireEvent.input(r.getByLabelText('Your email address'), { target: { value: 'taken@example.org' } });
    await fireEvent.submit(r.getByLabelText('Your email address').closest('form')!);
    await waitFor(() => expect(r.getByRole('alert').textContent).toBe('POP sent you a link a moment ago.'));
  });
});
