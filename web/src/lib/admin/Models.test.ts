// @vitest-environment jsdom
// The desk's printer models (#24): join a model waiting prints name to a
// printer on the tower, add an alias by hand, and take one away.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import type { ModelAlias } from '../generated/ModelAlias';
import type { PrinterModels } from '../generated/PrinterModels';
import Models from './Models.svelte';

type Call = { method: string; url: string; body: unknown };

/** A POP with `printers` on the tower and `unmatched` file models waiting. */
function pop(printers: string[], unmatched: string[]) {
  let aliases: ModelAlias[] = [];
  let next = 1;
  const calls: Call[] = [];
  const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      const body = typeof init.body === 'string' ? JSON.parse(init.body) : null;
      calls.push({ method, url, body });
      if (url === '/api/admin/models' && method === 'GET') {
        const joined = new Set(aliases.map((a) => a.file_model));
        const m: PrinterModels = {
          aliases,
          printers,
          unmatched: unmatched.filter((u) => !joined.has(u)).map((file_model) => ({ file_model, prints: 2 })),
        };
        return json(m);
      }
      if (url === '/api/admin/model-aliases' && method === 'POST') {
        if (aliases.some((a) => a.file_model.toLowerCase() === body.file_model.toLowerCase())) {
          return json({ error: 'POP has that alias already, perhaps spelled another way' }, 409);
        }
        const a: ModelAlias = { id: next++, file_model: body.file_model, printer_model: body.printer_model, created_at: 1 };
        aliases = [...aliases, a];
        return json(a, 201);
      }
      const d = /^\/api\/admin\/model-aliases\/(\d+)$/.exec(url);
      if (d && method === 'DELETE') {
        aliases = aliases.filter((a) => a.id !== Number(d[1]));
        return new Response(null, { status: 204 });
      }
      return json({ error: 'no such route' }, 404);
    }),
  );
  return calls;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('the desk’s printer models', () => {
  it('joins a model no printer fits to one the tower has', async () => {
    const calls = pop(['Ender-3 V2', 'Prusa MK4'], ['MK4S']);
    const r = render(Models);
    await waitFor(() => expect(r.getAllByTestId('unmatched')).toHaveLength(1));
    expect(r.getByTestId('unmatched').textContent).toContain('MK4S');
    expect(r.getByTestId('unmatched').textContent).toContain('2 waiting prints');
    const join = r.getByRole('button', { name: 'Join MK4S to the chosen model' }) as HTMLButtonElement;
    expect(join.disabled).toBe(true);
    await fireEvent.change(r.getByLabelText('Is a'), { target: { value: 'Prusa MK4' } });
    expect(join.disabled).toBe(false);
    await fireEvent.click(join);
    await waitFor(() => expect(r.getAllByTestId('alias')).toHaveLength(1));
    expect(calls.find((c) => c.method === 'POST')!.body).toEqual({ file_model: 'MK4S', printer_model: 'Prusa MK4' });
    expect(r.getByRole('status').textContent).toBe('A file sliced for “MK4S” now fits the Prusa MK4.');
    expect(r.queryAllByTestId('unmatched')).toHaveLength(0);
  });

  it('adds an alias by hand, shows POP’s refusal, and removes one', async () => {
    const calls = pop(['Ender-3 V2'], []);
    const r = render(Models);
    await waitFor(() => expect(r.getByText(/None\. POP matches a model/)).toBeTruthy());
    await fireEvent.input(r.getByLabelText('A file sliced for'), { target: { value: ' ENDER3V2-S1 ' } });
    await fireEvent.change(r.getByLabelText('fits the'), { target: { value: 'Ender-3 V2' } });
    await fireEvent.click(r.getByRole('button', { name: 'Add the alias' }));
    await waitFor(() => expect(r.getAllByTestId('alias')).toHaveLength(1));
    expect(calls.find((c) => c.method === 'POST')!.body).toEqual({ file_model: 'ENDER3V2-S1', printer_model: 'Ender-3 V2' });

    await fireEvent.input(r.getByLabelText('A file sliced for'), { target: { value: 'ender3v2-s1' } });
    await fireEvent.click(r.getByRole('button', { name: 'Add the alias' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toBe('POP has that alias already, perhaps spelled another way'));

    await fireEvent.click(r.getByRole('button', { name: 'Remove the alias of ENDER3V2-S1 for Ender-3 V2' }));
    await waitFor(() => expect(r.queryAllByTestId('alias')).toHaveLength(0));
    expect(calls.filter((c) => c.method === 'DELETE').map((c) => c.url)).toEqual(['/api/admin/model-aliases/1']);
  });

  it('says so when no printer on the tower has a model to join to', async () => {
    pop([], ['MK4S']);
    const r = render(Models);
    await waitFor(() => expect(r.getByText(/No printer on the tower has a model/)).toBeTruthy());
    expect(r.queryByLabelText('Is a')).toBeNull();
  });
});
