// @vitest-environment jsdom
// A member's home at the kiosk (#50, #51): their prints running now, and
// what else to do.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import MemberHome from './MemberHome.svelte';
import type { TowerPrinter } from '../generated/TowerPrinter';
import type { PrinterState } from '../generated/PrinterState';

const NOW = new Date(2026, 10, 16, 12, 11, 0);

function printer(id: string, s: Partial<PrinterState>, camera = true): TowerPrinter {
  return {
    id,
    name: id === 'x1' ? 'X1 Carbon' : 'Voron 2.4',
    state: { status: 'printing', progress: 0.23, layer: null, seconds_left: 9660, job: { name: 'enclosure_lid.gcode', owner: 'Alex Kim' }, error: null, held: false, position: null, ...s },
    watched: true,
    materials: [],
    training: null,
    camera,
    on_bed: null,
    line: null, drawing: null,
  };
}

function pop(mine: string[]) {
  const asked: { method: string; url: string }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      asked.push({ method: init.method ?? 'GET', url });
      if (url === '/api/me/printing') return new Response(JSON.stringify(mine.map((id) => ({ id }))), { status: 200 });
      if (url.endsWith('/report')) return new Response(JSON.stringify({ told: true }), { status: 202 });
      return new Response(JSON.stringify({ error: 'no such route' }), { status: 404 });
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const props = (printers: TowerPrinter[]) => ({
  printers,
  now: NOW,
  onprinters: vi.fn(),
  onnew: vi.fn(),
  oncamera: vi.fn(),
  onbed: vi.fn(),
});

describe('a member’s home at the kiosk', () => {
  it('shows their print running, its camera, and tells the space when something is wrong', async () => {
    const asked = pop(['x1']);
    const p = props([printer('x1', {}), printer('voron', { job: { name: 'someone_elses.gcode', owner: 'Sam' } })]);
    const r = render(MemberHome, p);
    await waitFor(() => expect(r.getAllByTestId('your-print')).toHaveLength(1));
    const mine = r.getByTestId('your-print');
    expect(mine.textContent).toContain('Your print on X1 Carbon');
    expect(mine.textContent).toContain('enclosure_lid');
    expect(mine.textContent).toContain('2 h 41 min left');
    expect(mine.textContent).not.toContain('someone_elses');
    await fireEvent.click(r.getByRole('button', { name: 'Watch camera' }));
    expect(p.oncamera).toHaveBeenCalledWith('x1');
    await fireEvent.click(r.getByRole('button', { name: 'Something’s wrong' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Told the group chat. Someone will take a look.'));
    expect(asked.filter((a) => a.method === 'POST').map((a) => a.url)).toEqual(['/api/printers/x1/report']);
  });

  it('sends a print done to its bed, and shows no camera button for a printer without one', async () => {
    pop(['x1']);
    const done = printer('x1', { status: 'done', progress: 1, seconds_left: null }, false);
    // As the server sends a finished print (#36): on the bed until cleared.
    done.on_bed = { job: done.state.job, since: 1 };
    const p = props([done]);
    const r = render(MemberHome, p);
    await waitFor(() => expect(r.getByRole('button', { name: 'Take it off the bed' })).toBeTruthy());
    expect(r.queryByRole('button', { name: 'Watch camera' })).toBeNull();
    expect(r.queryByRole('button', { name: 'Something’s wrong' })).toBeNull();
    await fireEvent.click(r.getByRole('button', { name: 'Take it off the bed' }));
    expect(p.onbed).toHaveBeenCalledWith('x1');
  });

  it('draws their print as it builds, when POP has its drawing (#95)', async () => {
    pop(['x1']);
    const r = render(MemberHome, props([{ ...printer('x1', {}), drawing: { layer: 3, layers: 10, fraction: 0.5, nozzle: null, approximate: false, stopped: false } }]));
    await waitFor(() => expect(r.getAllByTestId('your-print')).toHaveLength(1));
    const fig = r.getByTestId('your-print').querySelector('[data-testid="print-drawing"]') as HTMLElement;
    expect(fig.dataset.layer).toBe('3');
    expect(fig.textContent).toContain('On layer 4 of 10');
  });

  it('offers no camera for a printer that has none', async () => {
    pop(['x1']);
    const r = render(MemberHome, props([printer('x1', {}, false)]));
    await waitFor(() => expect(r.getByTestId('your-print')).toBeTruthy());
    expect(r.queryByRole('button', { name: 'Watch camera' })).toBeNull();
    expect(r.getByRole('button', { name: 'Something’s wrong' })).toBeTruthy();
  });

  it('says when nothing is printing for them, and leads to every printer', async () => {
    pop([]);
    const p = props([printer('x1', {})]);
    const r = render(MemberHome, p);
    await waitFor(() => expect(r.getByText('Nothing printing for you right now')).toBeTruthy());
    expect(r.queryAllByTestId('your-print')).toHaveLength(0);
    await fireEvent.click(r.getByRole('button', { name: /Every printer/ }));
    expect(p.onprinters).toHaveBeenCalled();
    await fireEvent.click(r.getByRole('button', { name: /Start a new print/ }));
    expect(p.onnew).toHaveBeenCalled();
  });
});

describe('the shelf from a member’s home (#79)', () => {
  it('is offered where POP reads filament, and opens it', async () => {
    pop([]);
    const onfilament = vi.fn();
    const r = render(MemberHome, { ...props([]), onfilament });
    await fireEvent.click(r.getByRole('button', { name: /^Filament/ }));
    expect(onfilament).toHaveBeenCalledOnce();
  });
  it('is not offered where POP reads none', () => {
    pop([]);
    const r = render(MemberHome, { ...props([]), onfilament: null });
    expect(r.queryByRole('button', { name: /^Filament/ })).toBeNull();
    expect(r.getByRole('button', { name: /^Every printer/ })).toBeTruthy();
  });
});
