// @vitest-environment jsdom
// Your prints, in the phone app's Prints tab (#41), against a stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import Prints from './Prints.svelte';
import type { Print } from '../generated/Print';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

type Call = { method: string; url: string; headers: Record<string, string>; body: unknown };

const now = Math.floor(Date.now() / 1000);

function made(id: string, filename: string, over: Partial<Print> = {}): Print {
  return {
    id,
    owner: { id: 1, name: 'grace' },
    filename,
    format: filename.endsWith('.3mf') ? 'gcode.3mf' : 'gcode',
    bytes: 10,
    created_at: now - 120,
    expires_at: now + 13 * 86400 + 60,
    expired_at: null,
    tell_me: null,
    plates: [
      {
        index: 1,
        slicer: 'OrcaSlicer 2.3.1',
        printer_model: 'Ender-3 V2',
        nozzles_mm: [0.4],
        estimated_seconds: 3600,
        filaments: [{ slot: 0, material: 'PLA', color: '#00AE42', grams: 20.4 }],
        total_grams: null,
        has_thumbnail: true,
      },
    ],
    ...over,
  };
}

/** A POP holding `prints`, recording what is asked of it. */
function pop(prints: Print[], refuse?: { status: number; error: string }) {
  const calls: Call[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      calls.push({ method, url, headers: (init.headers ?? {}) as Record<string, string>, body: init.body });
      const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
      if (url === '/api/prints' && method === 'GET') return json(prints);
      if (url === '/api/prints' && method === 'POST') {
        if (refuse) return json({ error: refuse.error }, refuse.status);
        const name = decodeURIComponent((init.headers as Record<string, string>)['X-Filename']!);
        const p = made('new', name, { created_at: now });
        prints = [p, ...prints];
        return json(p, 201);
      }
      const t = /^\/api\/prints\/([^/]+)\/tell-me$/.exec(url);
      if (t && method === 'PUT') {
        const on = (JSON.parse(String(init.body)) as { on: boolean }).on;
        prints = prints.map((p) => (p.id === decodeURIComponent(t[1]!) ? { ...p, tell_me: on } : p));
        return new Response(null, { status: 204 });
      }
      const m = /^\/api\/prints\/([^/]+)$/.exec(url);
      if (m && method === 'DELETE') {
        prints = prints.filter((p) => p.id !== decodeURIComponent(m[1]!));
        return new Response(null, { status: 204 });
      }
      return json({ error: 'no such route' }, 404);
    }),
  );
  return calls;
}

async function choose(r: { container: HTMLElement }, file: File) {
  const input = r.container.querySelector('input[type=file]') as HTMLInputElement;
  Object.defineProperty(input, 'files', { value: [file], configurable: true });
  await fireEvent.change(input);
}

describe('your prints', () => {
  it('send the chosen file as it is, named, and show what POP read', async () => {
    const calls = pop([]);
    const r = render(Prints);
    await waitFor(() => expect(r.getByText(/Nothing is waiting/)).toBeTruthy());
    const send = r.getByRole('button', { name: 'Send to the tower' }) as HTMLButtonElement;
    expect(send.disabled).toBe(true);
    const file = new File(['; sliced\n'], 'Grâce’s plate.gcode.3mf');
    await choose(r, file);
    expect(send.disabled).toBe(false);
    await fireEvent.click(send);
    await waitFor(() => expect(r.getByTestId('sent')).toBeTruthy());
    const post = calls.find((c) => c.method === 'POST')!;
    expect(post.url).toBe('/api/prints');
    expect(post.headers['Content-Type']).toBe('application/octet-stream');
    expect(post.headers['X-Filename']).toBe('Gr%C3%A2ce%E2%80%99s%20plate.gcode.3mf');
    expect(post.body).toBe(file);
    const sent = r.getByTestId('sent').textContent!;
    expect(sent).toContain('Grâce’s plate.gcode.3mf is waiting for you');
    expect(sent).toContain('for Ender-3 V2');
    expect(sent).toContain('about 1 h');
    expect(sent).toContain('PLA, 20 g');
    const img = r.getByTestId('sent').querySelector('img')!;
    expect(img.getAttribute('src')).toBe('/api/prints/new/plates/1/thumbnail');
    // And it is in the list, from POP's own answer.
    await waitFor(() => expect(r.getAllByTestId('print')).toHaveLength(1));
  });

  it('show POP’s refusal in its own words', async () => {
    pop([], { status: 409, error: 'you have as many prints waiting as you may' });
    const r = render(Prints);
    await choose(r, new File(['x'], 'a.gcode'));
    await fireEvent.click(r.getByRole('button', { name: 'Send to the tower' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toBe('you have as many prints waiting as you may'));
    expect(r.queryByTestId('sent')).toBeNull();
  });

  it('list waiting prints before expired ones, and delete only once confirmed', async () => {
    const calls = pop([
      made('gone', 'old.gcode', { created_at: now - 99, expired_at: now - 60 }),
      made('a1', 'bracket.gcode'),
    ]);
    const r = render(Prints);
    await waitFor(() => expect(r.getAllByTestId('print')).toHaveLength(2));
    const [first, second] = r.getAllByTestId('print');
    expect(first!.textContent).toContain('bracket.gcode');
    expect(first!.textContent).toContain('waits 13 more days');
    expect(second!.getAttribute('data-expired')).toBe('true');
    expect(second!.textContent).toContain('Not sent in time');

    await fireEvent.click(r.getByRole('button', { name: 'Delete bracket.gcode' }));
    expect(calls.some((c) => c.method === 'DELETE')).toBe(false);
    await fireEvent.click(r.getByRole('button', { name: 'Keep it' }));
    expect(calls.some((c) => c.method === 'DELETE')).toBe(false);
    await fireEvent.click(r.getByRole('button', { name: 'Delete bracket.gcode' }));
    await fireEvent.click(r.getByRole('button', { name: 'Delete it' }));
    await waitFor(() => expect(r.getAllByTestId('print')).toHaveLength(1));
    expect(calls.filter((c) => c.method === 'DELETE').map((c) => c.url)).toEqual(['/api/prints/a1']);
  });

  it('ask to be told when a print is done, only where POP sends messages', async () => {
    const calls = pop([made('a1', 'bracket.gcode', { tell_me: false }), made('b2', 'clip.gcode')]);
    const r = render(Prints);
    await waitFor(() => expect(r.getAllByTestId('print')).toHaveLength(2));
    const boxes = r.getAllByRole('checkbox', { name: /Tell me when it’s done/ });
    expect(boxes).toHaveLength(1);
    expect((boxes[0] as HTMLInputElement).checked).toBe(false);
    await fireEvent.click(boxes[0]!);
    await waitFor(() => expect((r.getByRole('checkbox') as HTMLInputElement).checked).toBe(true));
    await fireEvent.click(r.getByRole('checkbox'));
    await waitFor(() => expect((r.getByRole('checkbox') as HTMLInputElement).checked).toBe(false));
    expect(calls.filter((c) => c.method === 'PUT').map((c) => [c.url, c.body])).toEqual([
      ['/api/prints/a1/tell-me', '{"on":true}'],
      ['/api/prints/a1/tell-me', '{"on":false}'],
    ]);
  });
});
