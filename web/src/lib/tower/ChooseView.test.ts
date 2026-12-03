// @vitest-environment jsdom
// "Where should it print?" (#53) and "Your prints waiting" (#52), against a
// stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import ChooseView from './ChooseView.svelte';
import WaitingView from './WaitingView.svelte';
import type { CheckVerdict } from '../generated/CheckVerdict';
import type { Print } from '../generated/Print';
import type { PrintCheck } from '../generated/PrintCheck';
import type { PrinterState } from '../generated/PrinterState';
import type { TowerPrinter } from '../generated/TowerPrinter';

const NOW = new Date(2026, 10, 16, 12, 11, 0);
// "Sent" is counted from the real clock, as the screen counts it.
const at = Math.floor(Date.now() / 1000);

const PRINT: Print = {
  id: 'p1',
  owner: { id: 1, name: 'Alex' },
  filename: 'cable_clips.gcode',
  format: 'gcode',
  bytes: 10,
  created_at: at - 3600,
  expires_at: at + 86400,
  expired_at: null,
  tell_me: null,
  plates: [
    {
      index: 1,
      slicer: 'PrusaSlicer 2.9.4',
      printer_model: 'MK4S',
      nozzles_mm: [0.4],
      estimated_seconds: 42 * 60,
      filaments: [{ slot: 0, material: 'PLA', color: null, grams: 18 }],
      total_grams: null,
      has_thumbnail: false,
    },
  ],
};

function printer(id: string, s: Partial<PrinterState>, more: Partial<TowerPrinter> = {}): TowerPrinter {
  return {
    id,
    name: id,
    state: { status: 'idle', progress: null, layer: null, seconds_left: null, job: null, error: null, held: false, position: null, ...s },
    watched: true,
    materials: ['PLA', 'PETG'],
    training: null,
    camera: false,
    on_bed: null,
    line: null, drawing: null,
    ...more,
  };
}

const pass = (check: PrintCheck['check'], mode: PrintCheck['mode'] = 'warn'): PrintCheck => ({ check, mode, passed: true, reason: `${check}: fine` });
const verdict = (results: CheckVerdict['results']): CheckVerdict => ({
  results,
  blocked: results.some((r) => !r.passed && r.mode === 'block'),
  warned: results.some((r) => !r.passed && r.mode === 'warn'),
});

const spool = (id: string, material: string | null, color: string, grams: number) => ({
  id,
  name: `${material ?? ''} ${color}`.trim(),
  material,
  color,
  brand: null,
  bought: null,
  swatch: null,
  grams,
  running_low: false,
});
const SHELF = {
  spools: [spool('s-black', 'PLA', 'Black', 950), spool('s-coral', 'PLA', 'Coral', 680), spool('s-blue', 'PETG', 'Blue', 1000), spool('s-what', null, 'Gray', 300)],
  unweighed: [],
  live: true,
  error: null,
};

function pop(
  verdicts: Record<string, CheckVerdict>,
  sendAnswer: Response = new Response(JSON.stringify({ sent_as: 'x' }), { status: 200 }),
  shelf: { spools: unknown[]; last: string | null } = { spools: SHELF.spools, last: null },
) {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      const c = /^\/api\/prints\/p1\/printers\/([^/]+)\/checks$/.exec(url);
      if (c) return new Response(JSON.stringify(verdicts[decodeURIComponent(c[1]!)]), { status: 200 });
      if (url === '/api/prints/p1/send') return sendAnswer.clone();
      if (url === '/api/filament') return new Response(JSON.stringify({ ...SHELF, spools: shelf.spools }), { status: 200 });
      if (/^\/api\/printers\/[^/]+\/spool$/.test(url)) return new Response(JSON.stringify({ spool: shelf.last }), { status: 200 });
      if (url.endsWith('/line')) return new Response(JSON.stringify({ place: 1 }), { status: 200 });
      if (url === '/api/prints') return new Response(JSON.stringify([PRINT]), { status: 200 });
      if (url === '/api/prints/p1/printers') return new Response(JSON.stringify([{ id: 'right', name: 'Mk4 Right', model: 'MK4S', plates: [], fits: true }]), { status: 200 });
      return new Response(JSON.stringify({ error: 'no such route' }), { status: 404 });
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const ALL_PASS = verdict([pass('training', 'block'), pass('bed_cleared', 'block'), pass('model'), pass('material')]);

describe('choosing a printer', () => {
  it('offers free printers the checks pass first, each other one with what it is doing and why', async () => {
    pop({
      right: ALL_PASS,
      left: ALL_PASS,
      mini: ALL_PASS,
      ender: ALL_PASS,
      voron: verdict([{ check: 'training', mode: 'block', passed: false, reason: 'Training: This printer needs advanced training. Ask an admin once you have it.' }]),
      x1: verdict([{ check: 'model', mode: 'warn', passed: false, reason: 'Printer model: it was sliced for the MK4S, and this printer is the X1C.' }]),
    });
    const printers = [
      printer('voron', {}),
      printer('left', { status: 'printing', progress: 0.5, seconds_left: 2280, job: { name: 'a.gcode', owner: 'Sam' } }),
      printer('mini', { status: 'done', job: { name: 'keycaps.gcode', owner: 'Jo Lee' } }, { on_bed: { job: { name: 'keycaps.gcode', owner: 'Jo Lee' }, since: 1 } }),
      printer('ender', { status: 'needs_hand', job: { name: 'b.gcode', owner: 'Sam' } }),
      printer('x1', {}),
      printer('right', {}),
    ];
    const r = render(ChooseView, { print: PRINT, printers, now: NOW, onback: vi.fn(), onsent: vi.fn(), onbed: vi.fn(), onhand: vi.fn() });
    await waitFor(() => expect(r.getAllByTestId('choose-printer').map((c) => c.getAttribute('data-kind'))).toEqual(['go', 'warn', 'wait', 'bed', 'hand', 'blocked']));
    const cards = r.getAllByTestId('choose-printer');
    expect(cards.map((c) => within(c).getByRole('heading').textContent)).toEqual(['right', 'x1', 'left', 'mini', 'ender', 'voron']);
    expect(cards[0]!.textContent).toContain('Takes PLA, PETG. Bed is clear.');
    expect(cards[1]!.textContent).toContain('it was sliced for the MK4S');
    expect(cards[2]!.textContent).toContain('You can wait in line for it.');
    expect(cards[3]!.textContent).toContain('Jo’s keycaps is still on the bed.');
    expect(cards[5]!.textContent).toContain('needs advanced training');
    expect(within(cards[5]!).getByRole('button', { name: 'Can’t print here' }).hasAttribute('disabled')).toBe(true);
  });

  it('prints where it may, and somewhere it warns of only once the member says so', async () => {
    const warned = verdict([{ check: 'model', mode: 'warn', passed: false, reason: 'Printer model: sliced for another.' }]);
    const asked = pop({ right: ALL_PASS, x1: warned });
    const onsent = vi.fn();
    const r = render(ChooseView, { print: PRINT, printers: [printer('right', {}), printer('x1', {})], now: NOW, onback: vi.fn(), onsent, onbed: vi.fn(), onhand: vi.fn() });
    await waitFor(() => expect(r.getAllByTestId('choose-printer')[1]!.getAttribute('data-kind')).toBe('warn'));
    const x1 = r.getAllByTestId('choose-printer')[1]!;
    await fireEvent.click(within(x1).getByRole('button', { name: 'Print here?' }));
    expect(asked.some((a) => a.method === 'POST')).toBe(false);
    await fireEvent.click(within(x1).getByRole('button', { name: 'Print here anyway' }));
    await waitFor(() => expect(onsent).toHaveBeenCalledTimes(1));
    expect(asked.filter((a) => a.method === 'POST')).toEqual([{ method: 'POST', url: '/api/prints/p1/send', body: { printer: 'x1', carry_on: true } }]);
    cleanup();
    const again = pop({ right: ALL_PASS });
    const s = render(ChooseView, { print: PRINT, printers: [printer('right', {})], now: NOW, onback: vi.fn(), onsent: vi.fn(), onbed: vi.fn(), onhand: vi.fn() });
    await waitFor(() => expect(s.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(s.getByRole('button', { name: 'Print here' }));
    await waitFor(() => expect(again.filter((a) => a.method === 'POST')[0]?.body).toEqual({ printer: 'right', carry_on: false }));
  });

  it('shows POP’s refusal on its printer, waits in line, and opens a bed or a printer that needs a hand', async () => {
    const asked = pop({ right: ALL_PASS, left: ALL_PASS, mini: ALL_PASS, ender: ALL_PASS }, new Response(JSON.stringify({ error: 'The printer wouldn’t start it: Klippy Disconnected', checks: null }), { status: 409 }));
    const onbed = vi.fn();
    const onhand = vi.fn();
    const printers = [
      printer('right', {}),
      printer('left', { status: 'printing', progress: 0.5 }),
      printer('mini', { status: 'done' }, { on_bed: { job: null, since: 1 } }),
      printer('ender', { status: 'needs_hand' }),
    ];
    const r = render(ChooseView, { print: PRINT, printers, now: NOW, onback: vi.fn(), onsent: vi.fn(), onbed, onhand });
    await waitFor(() => expect(r.getAllByTestId('choose-printer')[0]!.getAttribute('data-kind')).toBe('go'));
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    await waitFor(() => expect(r.getByText('The printer wouldn’t start it: Klippy Disconnected')).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Wait for this one' }));
    await waitFor(() => expect(r.getByText(/You’re number 1 in line/)).toBeTruthy());
    expect(asked.some((a) => a.method === 'POST' && a.url === '/api/printers/left/line')).toBe(true);
    await fireEvent.click(r.getByRole('button', { name: 'I’ve cleared the bed' }));
    expect(onbed).toHaveBeenCalledWith('mini');
    await fireEvent.click(r.getByRole('button', { name: 'See what happened' }));
    expect(onhand).toHaveBeenCalledWith('ender');
  });
});

describe('your prints waiting', () => {
  it('lists each with what POP read and which printers it was sliced for, to choose a printer', async () => {
    pop({});
    const onchoose = vi.fn();
    const r = render(WaitingView, { onback: vi.fn(), onchoose });
    await waitFor(() => expect(r.getByTestId('waiting-print').textContent).toContain('Sliced for Mk4 Right'));
    const p = r.getByTestId('waiting-print').textContent!;
    expect(p).toContain('cable_clips');
    expect(p).toContain('for MK4S');
    expect(p).toContain('Sent 1 hour ago');
    await fireEvent.click(r.getByRole('button', { name: 'Choose a printer' }));
    expect(onchoose).toHaveBeenCalledWith(PRINT);
  });
});

describe('your prints waiting, of which some fit no printer', () => {
  it('leaves out an expired one, and says when no printer here is the one it was sliced for', async () => {
    const other: Print = { ...PRINT, id: 'p2', filename: 'lamp_shade.gcode' };
    const gone: Print = { ...PRINT, id: 'p3', filename: 'old.gcode', expired_at: at - 60 };
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string) => {
        if (url === '/api/prints') return new Response(JSON.stringify([PRINT, other, gone]), { status: 200 });
        const fits = url === '/api/prints/p1/printers';
        return new Response(JSON.stringify([{ id: 'right', name: 'Mk4 Right', model: 'MK4', plates: [], fits }]), { status: 200 });
      }),
    );
    const r = render(WaitingView, { onback: vi.fn(), onchoose: vi.fn() });
    await waitFor(() => expect(r.getAllByTestId('waiting-print')).toHaveLength(2));
    const [one, two] = r.getAllByTestId('waiting-print');
    await waitFor(() => expect(two!.textContent).toContain('Sliced for a printer that isn’t here: you can still choose one'));
    expect(one!.textContent).toContain('Sliced for Mk4 Right');
    expect(r.queryByText('old')).toBeNull();
  });
});

describe('which spool is on the printer (#78)', () => {
  const base = { print: PRINT, now: NOW, onback: vi.fn(), onbed: vi.fn(), onhand: vi.fn(), filament: true };

  it('asks before sending, offers the print’s material, chooses last time’s spool, and sends from it', async () => {
    const asked = pop({ right: ALL_PASS }, undefined, { spools: SHELF.spools, last: 's-coral' });
    const onsent = vi.fn();
    const r = render(ChooseView, { ...base, printers: [printer('right', {})], onsent });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    const picker = await waitFor(() => r.getByTestId('spool-picker'));
    expect(within(picker).getByRole('heading').textContent).toBe('Which spool is on the right?');
    const offered = await waitFor(() => {
      const s = within(picker).getAllByTestId('spool');
      expect(s.length).toBeGreaterThan(0);
      return s;
    });
    // PLA, and the one that doesn't say; never the PETG.
    expect(offered.map((b) => b.querySelector('.name')!.textContent)).toEqual(['PLA Black', 'PLA Coral', 'Gray']);
    expect(offered.map((b) => b.getAttribute('aria-checked'))).toEqual(['false', 'true', 'false']);
    expect(offered[1]!.textContent).toContain('on it last time');
    expect(asked.some((a) => a.method === 'POST')).toBe(false);
    await fireEvent.click(offered[0]!);
    await fireEvent.click(within(picker).getByRole('button', { name: 'Print from this spool' }));
    await waitFor(() => expect(onsent).toHaveBeenCalledTimes(1));
    expect(asked.filter((a) => a.method === 'POST')).toEqual([
      { method: 'POST', url: '/api/prints/p1/send', body: { printer: 'right', carry_on: false, spool: 's-black' } },
    ]);
    expect(r.queryByTestId('spool-picker')).toBeNull();
  });

  it('lets the member go back without sending, and chooses nothing for them when it can’t tell', async () => {
    const asked = pop({ right: ALL_PASS });
    const r = render(ChooseView, { ...base, printers: [printer('right', {})], onsent: vi.fn() });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    const picker = await waitFor(() => r.getByTestId('spool-picker'));
    await waitFor(() => expect(within(picker).getAllByTestId('spool')).toHaveLength(3));
    expect(within(picker).getByRole('button', { name: 'Print from this spool' }).hasAttribute('disabled')).toBe(true);
    await fireEvent.click(within(picker).getByRole('button', { name: 'Cancel' }));
    expect(r.queryByTestId('spool-picker')).toBeNull();
    expect(asked.some((a) => a.method === 'POST')).toBe(false);
  });

  it('says when the shelf has none of the print’s material', async () => {
    pop({ right: ALL_PASS }, undefined, { spools: [spool('s-blue', 'PETG', 'Blue', 1000)], last: null });
    const r = render(ChooseView, { ...base, printers: [printer('right', {})], onsent: vi.fn() });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    const none = await waitFor(() => r.getByTestId('no-spools'));
    expect(none.textContent).toBe('There’s no PLA on the shelf.');
    expect(r.getByRole('button', { name: 'Print from this spool' }).hasAttribute('disabled')).toBe(true);
  });

  it('says when a spool hasn’t enough, and offers ones that have (#54)', async () => {
    const short = new Response(
      JSON.stringify({
        error: 'The print needs about 18 g, and the spool has 5 g left.',
        checks: null,
        short: { spool: 's-coral', material: 'PLA', color: 'Coral', needed: 18, left: 5 },
      }),
      { status: 409 },
    );
    const asked = pop({ right: ALL_PASS }, short, { spools: SHELF.spools, last: 's-coral' });
    const onsent = vi.fn();
    const r = render(ChooseView, { ...base, printers: [printer('right', {})], onsent });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    const picker = await waitFor(() => r.getByTestId('spool-picker'));
    await waitFor(() => expect(within(picker).getByRole('button', { name: 'Print from this spool' }).hasAttribute('disabled')).toBe(false));
    await fireEvent.click(within(picker).getByRole('button', { name: 'Print from this spool' }));
    const shortOf = await waitFor(() => r.getByTestId('not-enough'));
    expect(within(shortOf).getByRole('heading').textContent).toBe('cable_clips needs about 18 g. The spool on the right has about 5 g.');
    expect(r.queryByTestId('spool-picker')).toBeNull();
    expect(onsent).not.toHaveBeenCalled();
    // The PLA spools with enough, and the one that doesn't say; never Coral itself, or PETG.
    const enough = await waitFor(() => {
      const e = within(shortOf).getAllByTestId('enough-spool');
      expect(e.length).toBeGreaterThan(0);
      return e;
    });
    expect(enough.map((e) => e.querySelector('.title')!.textContent)).toEqual(['Print it from PLA Black', 'Print it from Gray']);
    await fireEvent.click(within(enough[0]!).getByRole('button', { name: 'Use it' }));
    await waitFor(() => expect(asked.filter((a) => a.method === 'POST')).toHaveLength(2));
    expect(asked.filter((a) => a.method === 'POST')[1]!.body).toEqual({ printer: 'right', carry_on: false, spool: 's-black' });
    // That send answered (short again, here) before going on.
    await waitFor(() => expect(within(r.getByTestId('not-enough')).getAllByRole('button', { name: 'Use it' })[0]!.hasAttribute('disabled')).toBe(false));
    // Another color: back to every spool.
    await fireEvent.click(within(r.getByTestId('not-enough')).getByRole('button', { name: 'Choose a spool' }));
    expect(r.queryByTestId('not-enough')).toBeNull();
    expect(r.getByTestId('spool-picker')).toBeTruthy();
  });

  it('goes back to the printers from “not enough”', async () => {
    const short = new Response(
      JSON.stringify({ error: 'short', checks: null, short: { spool: 's-coral', material: 'PLA', color: 'Coral', needed: 18, left: 5 } }),
      { status: 409 },
    );
    pop({ right: ALL_PASS }, short, { spools: SHELF.spools, last: 's-coral' });
    const r = render(ChooseView, { ...base, printers: [printer('right', {})], onsent: vi.fn() });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    const picker = await waitFor(() => r.getByTestId('spool-picker'));
    await waitFor(() => expect(within(picker).getByRole('button', { name: 'Print from this spool' }).hasAttribute('disabled')).toBe(false));
    await fireEvent.click(within(picker).getByRole('button', { name: 'Print from this spool' }));
    await fireEvent.click(await waitFor(() => r.getByRole('button', { name: 'Back to the printers' })));
    expect(r.queryByTestId('not-enough')).toBeNull();
    expect(r.getAllByTestId('choose-printer')).toHaveLength(1);
  });

  it('still says any other refusal on its printer', async () => {
    const refused = new Response(JSON.stringify({ error: 'The right is printing, so it can’t take a print now.', checks: null, short: null }), { status: 409 });
    pop({ right: ALL_PASS }, refused, { spools: SHELF.spools, last: 's-coral' });
    const r = render(ChooseView, { ...base, printers: [printer('right', {})], onsent: vi.fn() });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    const picker = await waitFor(() => r.getByTestId('spool-picker'));
    await waitFor(() => expect(within(picker).getByRole('button', { name: 'Print from this spool' }).hasAttribute('disabled')).toBe(false));
    await fireEvent.click(within(picker).getByRole('button', { name: 'Print from this spool' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toContain('can’t take a print now'));
    expect(r.queryByTestId('not-enough')).toBeNull();
  });

  it('carries on past a warning through the spool asked for', async () => {
    const warned = verdict([{ check: 'model', mode: 'warn', passed: false, reason: 'Printer model: sliced for another.' }]);
    const asked = pop({ x1: warned }, undefined, { spools: SHELF.spools, last: 's-black' });
    const onsent = vi.fn();
    const r = render(ChooseView, { ...base, printers: [printer('x1', {})], onsent });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here?' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here?' }));
    await fireEvent.click(r.getByRole('button', { name: 'Print here anyway' }));
    const picker = await waitFor(() => r.getByTestId('spool-picker'));
    await waitFor(() => expect(within(picker).getByRole('button', { name: 'Print from this spool' }).hasAttribute('disabled')).toBe(false));
    await fireEvent.click(within(picker).getByRole('button', { name: 'Print from this spool' }));
    await waitFor(() => expect(onsent).toHaveBeenCalledTimes(1));
    expect(asked.filter((a) => a.method === 'POST')[0]?.body).toEqual({ printer: 'x1', carry_on: true, spool: 's-black' });
  });

  it('asks nothing where POP reads no filament', async () => {
    const asked = pop({ right: ALL_PASS });
    const onsent = vi.fn();
    const r = render(ChooseView, { ...base, filament: false, printers: [printer('right', {})], onsent });
    await waitFor(() => expect(r.getByRole('button', { name: 'Print here' })).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Print here' }));
    await waitFor(() => expect(onsent).toHaveBeenCalledTimes(1));
    expect(r.queryByTestId('spool-picker')).toBeNull();
    expect(asked.filter((a) => a.method === 'POST')[0]?.body).toEqual({ printer: 'right', carry_on: false });
  });
});
