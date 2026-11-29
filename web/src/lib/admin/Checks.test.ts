// @vitest-environment jsdom
// The desk's checks (#43): each tower-wide, and a printer that does
// otherwise.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import type { AdminPrinter } from '../generated/AdminPrinter';
import type { CheckSettings } from '../generated/CheckSettings';
import Checks from './Checks.svelte';

type Call = { method: string; url: string; body: unknown };

function pop() {
  const s: CheckSettings = {
    tower: [
      { check: 'training', mode: 'block' },
      { check: 'bed_cleared', mode: 'block' },
      { check: 'model', mode: 'warn' },
      { check: 'material', mode: 'warn' },
    ],
    overrides: [],
  };
  const calls: Call[] = [];
  const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      const body = typeof init.body === 'string' ? JSON.parse(init.body) : null;
      calls.push({ method, url, body });
      if (url === '/api/admin/checks' && method === 'GET') return json(s);
      const t = /^\/api\/admin\/checks\/([a-z_]+)$/.exec(url);
      if (t && method === 'PUT') {
        s.tower = s.tower.map((c) => (c.check === t[1] ? { ...c, mode: body.mode } : c));
        return new Response(null, { status: 204 });
      }
      const p = /^\/api\/admin\/printers\/([^/]+)\/checks\/([a-z_]+)$/.exec(url);
      if (p && method === 'PUT') {
        const printer = decodeURIComponent(p[1]!);
        s.overrides = s.overrides.filter((o) => !(o.printer === printer && o.check === p[2]));
        if (body.mode !== null) s.overrides.push({ printer, check: p[2] as never, mode: body.mode });
        return new Response(null, { status: 204 });
      }
      return json({ error: 'no such route' }, 404);
    }),
  );
  return calls;
}

const printer = (bam_id: string, name: string, tower: AdminPrinter['tower']): AdminPrinter =>
  ({ bam_id, name, tower, ready: true, connection: 'moonraker', problems: [], categories: [] }) as unknown as AdminPrinter;

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('the desk’s checks', () => {
  it('sets a check tower-wide', async () => {
    const calls = pop();
    const r = render(Checks, { printers: [] });
    await waitFor(() => expect(r.getAllByTestId('check')).toHaveLength(4));
    const model = within(r.getByRole('radiogroup', { name: 'Printer model, on every printer' }));
    expect(model.getByRole('radio', { name: 'Warn' }).getAttribute('aria-checked')).toBe('true');
    await fireEvent.click(model.getByRole('radio', { name: 'Block' }));
    await waitFor(() => expect(model.getByRole('radio', { name: 'Block' }).getAttribute('aria-checked')).toBe('true'));
    expect(calls.filter((c) => c.method === 'PUT')).toEqual([{ method: 'PUT', url: '/api/admin/checks/model', body: { mode: 'block' } }]);
    // The mode it is already in asks nothing.
    await fireEvent.click(model.getByRole('radio', { name: 'Block' }));
    expect(calls.filter((c) => c.method === 'PUT')).toHaveLength(1);
  });

  it('sets a printer on the tower to do otherwise, and back to the tower’s', async () => {
    const calls = pop();
    const r = render(Checks, { printers: [printer('v1', 'Voron 2.4', 'added'), printer('m1', 'MK4', 'offered')] });
    await waitFor(() => expect(r.getByText('None: every printer does as above.')).toBeTruthy());
    // Only printers on the tower are offered.
    const options = [...(r.getByLabelText('On') as HTMLSelectElement).options].map((o) => o.textContent);
    expect(options).toEqual(['printer…', 'Voron 2.4']);
    await fireEvent.change(r.getByLabelText('On'), { target: { value: 'v1' } });
    await fireEvent.change(r.getByLabelText('the check'), { target: { value: 'material' } });
    await fireEvent.change(r.getByLabelText('is'), { target: { value: 'off' } });
    await fireEvent.click(r.getByRole('button', { name: 'Set it' }));
    await waitFor(() => expect(r.getByTestId('override').textContent).toContain('Voron 2.4: material is off'));
    await fireEvent.click(r.getByRole('button', { name: 'Make Voron 2.4 do as the tower does for material' }));
    await waitFor(() => expect(r.queryAllByTestId('override')).toHaveLength(0));
    expect(calls.filter((c) => c.method === 'PUT').map((c) => [c.url, c.body])).toEqual([
      ['/api/admin/printers/v1/checks/material', { mode: 'off' }],
      ['/api/admin/printers/v1/checks/material', { mode: null }],
    ]);
  });
});
