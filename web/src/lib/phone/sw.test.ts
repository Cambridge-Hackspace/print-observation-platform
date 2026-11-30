// POP's service worker (#70): public/sw.js, run here with a stand-in for
// the worker's global.
import { readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';

const source = readFileSync(new URL('../../../public/sw.js', import.meta.url), 'utf8');

function worker(open: { url: string }[] = []) {
  const handlers: Record<string, (e: unknown) => void> = {};
  const shown: unknown[] = [];
  const opened: string[] = [];
  const navigated: string[] = [];
  const clients = open.map((c) => ({ ...c, focus: vi.fn(async () => {}), navigate: vi.fn(async (u: string) => navigated.push(u)) }));
  const self = {
    addEventListener: (type: string, f: (e: unknown) => void) => (handlers[type] = f),
    registration: { showNotification: vi.fn(async (title: string, opts: unknown) => shown.push({ title, ...(opts as object) })) },
    clients: { matchAll: vi.fn(async () => clients), openWindow: vi.fn(async (u: string) => opened.push(u)) },
    location: { origin: 'https://pop.example.org' },
  };
  new Function('self', source)(self);
  let waited: Promise<unknown> = Promise.resolve();
  const fire = async (type: string, e: object) => {
    handlers[type]!({ ...e, waitUntil: (p: Promise<unknown>) => (waited = p) });
    await waited;
  };
  return { fire, shown, opened, navigated, clients };
}

describe('the service worker', () => {
  it('shows each alert POP pushes, as POP wrote it', async () => {
    const w = worker();
    const alert = { title: 'Your print is done', body: 'benchy.gcode on the Voron 2.4.', url: 'https://pop.example.org/', tag: 'done:1' };
    await w.fire('push', { data: { json: () => alert } });
    expect(w.shown).toEqual([
      { title: 'Your print is done', body: 'benchy.gcode on the Voron 2.4.', tag: 'done:1', icon: '/icon-192.png', data: { url: 'https://pop.example.org/' } },
    ]);
  });

  it('shows something plain for a push that isn’t POP’s', async () => {
    const w = worker();
    await w.fire('push', { data: { json: () => { throw new SyntaxError('not JSON'); } } });
    await w.fire('push', { data: null });
    expect(w.shown.map((s) => (s as { title: string }).title)).toEqual(['POP', 'POP']);
  });

  it('opens POP’s page when the alert is tapped, and never another site', async () => {
    const close = vi.fn();
    const w = worker();
    await w.fire('notificationclick', { notification: { close, data: { url: 'https://pop.example.org/#prints' } } });
    expect(close).toHaveBeenCalled();
    await w.fire('notificationclick', { notification: { close, data: { url: 'https://evil.example/' } } });
    expect(w.opened).toEqual(['https://pop.example.org/#prints', 'https://pop.example.org/']);
    // With POP already open, that window is brought up instead.
    const open = worker([{ url: 'https://pop.example.org/' }]);
    await open.fire('notificationclick', { notification: { close, data: { url: 'https://pop.example.org/#you' } } });
    expect(open.opened).toEqual([]);
    expect(open.navigated).toEqual(['https://pop.example.org/#you']);
  });
});
