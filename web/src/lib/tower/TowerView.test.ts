// @vitest-environment jsdom
// The tower's home screen (#49), rendered from a given state.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, within } from '@testing-library/svelte';
import TowerView from './TowerView.svelte';
import type { ScreenState } from '../screen';
import type { TowerPrinter } from '../generated/TowerPrinter';
import type { PrinterState } from '../generated/PrinterState';

afterEach(cleanup);

const state = (s: Partial<PrinterState> & Pick<PrinterState, 'status'>): PrinterState => ({
  progress: null,
  layer: null,
  seconds_left: null,
  job: null,
  error: null,
  held: false,
  position: null,
  ...s,
});
const printer = (name: string, s: PrinterState, more: Partial<TowerPrinter> = {}): TowerPrinter => ({
  id: `id-${name}`,
  name,
  state: s,
  watched: true,
  materials: [],
  training: null,
  camera: false,
  // As the server sends a finished print (#36): on the bed until cleared.
  on_bed: s.status === 'done' ? { job: s.job, since: 0 } : null, line: null, drawing: null,
  ...more,
});
const screen = (printers: TowerPrinter[], public_url: string | null = null): ScreenState => ({
  status: { version: '0.1.0', schema_version: 6, public_url },
  printers,
  told: [],
  filament: null,
});
const NOW = new Date(2026, 10, 16, 12, 11);

const TOWER = [
  printer('Voron 2.4', state({ status: 'idle' }), { training: 'advanced' }),
  printer('Mk4 Left', state({ status: 'printing', progress: 0.81, seconds_left: 2280, job: { name: 'gear_housing.gcode', owner: 'Dev Patel' } })),
  printer('Ender 3', state({ status: 'needs_hand', progress: 0.37, error: { words: 'The filament ran out', raw: 'runout', known: true, key: null } })),
  printer('Mini+', state({ status: 'done', job: { name: 'keycap_set.gcode', owner: 'Jo' } })),
];

describe('the tower', () => {
  it('shows one card per printer, most needed first, as the server sent them', () => {
    const { getAllByTestId } = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW });
    const cards = getAllByTestId('printer');
    expect(cards.map((c) => within(c).getByRole('heading').textContent)).toEqual([
      'Ender 3',
      'Mk4 Left',
      'Mini+',
      'Voron 2.4',
    ]);
    expect(cards.map((c) => c.dataset.need)).toEqual(['needs_hand', 'printing', 'done', 'free']);
  });

  it('draws a printing card’s print as it builds, from above, and the printer for the rest (#95)', () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response('none', { status: 404 })));
    const drawn = TOWER.map((p) => (p.name === 'Mk4 Left' ? { ...p, drawing: { layer: 3, layers: 10, fraction: 0.5, nozzle: null, approximate: false, stopped: false } } : p));
    const { getAllByTestId } = render(TowerView, { screen: screen(drawn), connection: 'live', now: NOW });
    const figs = getAllByTestId('print-drawing');
    expect(figs).toHaveLength(1);
    expect(figs[0]!.closest('[data-testid="printer"]')!.querySelector('h2')!.textContent).toBe('Mk4 Left');
    expect(figs[0]!.dataset.layer).toBe('3');
    // Until its drawing arrives, or when there is none, the printer is drawn.
    expect(figs[0]!.querySelector('svg')).not.toBeNull();
    vi.unstubAllGlobals();
  });

  it('says each card in words, with the owner by first name', () => {
    const { getAllByTestId } = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW });
    const mk4 = getAllByTestId('printer')[1]!;
    expect(mk4.textContent).toContain('Dev’s gear_housing');
    expect(mk4.textContent).toContain('81% · 38 min left');
    expect(mk4.textContent).toContain('done about 12:49 PM');
    expect(within(mk4).getByRole('progressbar').getAttribute('aria-valuenow')).toBe('81');
    const ender = getAllByTestId('printer')[0]!;
    expect(ender.textContent).toContain('Stopped at 37% · The filament ran out');
  });

  it('opens a printer that needs a hand, or one with a print on its bed, when it is tapped, and only those', async () => {
    const onopen = vi.fn();
    const onbed = vi.fn();
    const { getAllByTestId } = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW, onopen, onbed });
    const cards = getAllByTestId('printer');
    // Needs a hand, printing, done, free.
    expect(cards.map((c) => within(c).queryAllByRole('button').length)).toEqual([1, 0, 1, 0]);
    for (const c of [cards[1]!, cards[3]!]) await fireEvent.click(c);
    expect(onopen).not.toHaveBeenCalled();
    expect(onbed).not.toHaveBeenCalled();
    await fireEvent.click(within(cards[0]!).getByRole('button', { name: 'See what Ender 3 needs' }));
    expect(onopen).toHaveBeenCalledWith('id-Ender 3');
    // The done one opens its bed (#47), not what it needs.
    await fireEvent.click(within(cards[2]!).getByRole('button', { name: "Clear Mini+'s bed" }));
    expect(onbed).toHaveBeenCalledWith('id-Mini+');
    expect(onopen).toHaveBeenCalledTimes(1);
  });

  it('counts each state in the header', () => {
    const { getByRole } = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW });
    const tally = getByRole('list', { name: 'Printers by state' });
    expect([...tally.querySelectorAll('li')].map((li) => li.textContent?.trim())).toEqual([
      '1 needs a hand',
      '1 printing',
      '1 done',
      '1 free',
    ]);
  });

  it('offers a printer’s camera, full screen, only for one that has a camera', async () => {
    const oncamera = vi.fn();
    const printers = [
      printer('Voron 2.4', state({ status: 'printing', progress: 0.4 }), { camera: true, on_bed: null }),
      printer('Mk4', state({ status: 'idle' })),
      printer('Ender 3', state({ status: 'needs_hand', progress: 0.3 }), { camera: true, on_bed: null }),
    ];
    const r = render(TowerView, { screen: screen(printers), connection: 'live', now: NOW, oncamera });
    expect(r.queryByRole('button', { name: "Watch Mk4's camera" })).toBeNull();
    await fireEvent.click(r.getByRole('button', { name: "Watch Voron 2.4's camera" }));
    expect(oncamera).toHaveBeenCalledWith('id-Voron 2.4');
    // On a card that needs a hand too: the camera, not the card, is what opens.
    await fireEvent.click(r.getByRole('button', { name: "Watch Ender 3's camera" }));
    expect(oncamera).toHaveBeenLastCalledWith('id-Ender 3');
  });

  it('gives each printing printer a QR code that follows that print on a phone', () => {
    const printers = [
      printer('Voron 2.4', state({ status: 'printing', progress: 0.4, seconds_left: 600, job: { name: 'gear.gcode', owner: null } })),
      printer('Mk4', state({ status: 'idle' })),
    ];
    const withUrl = render(TowerView, { screen: screen(printers, 'https://pop.example.org'), connection: 'live', now: NOW });
    const qr = withUrl.getByRole('img', { name: 'Follow Voron 2.4 on your phone' });
    expect(qr.getAttribute('data-text')).toBe(`https://pop.example.org/#watch/${encodeURIComponent(printers[0]!.id)}`);
    // Only a print is followed: an idle printer has nothing to follow.
    expect(withUrl.queryByRole('img', { name: 'Follow Mk4 on your phone' })).toBeNull();
    cleanup();
    // No public address, nowhere for a phone to go.
    const without = render(TowerView, { screen: screen(printers), connection: 'live', now: NOW });
    expect(without.queryByRole('img', { name: /^Follow / })).toBeNull();
  });

  it('keeps the tap prompt, and shows the phone QR code only when POP knows its address', () => {
    const without = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW });
    expect(without.getByText('Tap your card to start printing')).toBeTruthy();
    expect(without.queryByRole('img', { name: /QR code/ })).toBeNull();
    cleanup();
    const withUrl = render(TowerView, {
      screen: screen(TOWER, 'https://pop.example.org'),
      connection: 'live',
      now: NOW,
    });
    expect(withUrl.getByRole('img', { name: 'A QR code for https://pop.example.org' })).toBeTruthy();
  });

  it('says when what it shows may be out of date', () => {
    const live = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW });
    expect(live.queryByRole('status')).toBeNull();
    cleanup();
    const away = render(TowerView, { screen: screen(TOWER), connection: 'reconnecting', now: NOW });
    expect(away.getByRole('status').textContent).toContain('may be out of date');
  });

  it('says how to get printers when it has none', () => {
    const { getByText } = render(TowerView, { screen: screen([]), connection: 'live', now: NOW });
    expect(getByText(/an admin adds them from BAM!/)).toBeTruthy();
  });
});

describe('the filament button (#77)', () => {
  const stock = { live: true, colors: [] };
  it('is there only where POP reads filament, and opens it', async () => {
    const onfilament = vi.fn();
    const none = render(TowerView, { screen: screen(TOWER), connection: 'live', now: NOW, onfilament });
    expect(none.queryByRole('button', { name: 'Filament' })).toBeNull();
    cleanup();
    const r = render(TowerView, { screen: { ...screen(TOWER), filament: stock }, connection: 'live', now: NOW, onfilament });
    await fireEvent.click(r.getByRole('button', { name: 'Filament' }));
    expect(onfilament).toHaveBeenCalledOnce();
  });
});
