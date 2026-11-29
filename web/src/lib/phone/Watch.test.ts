// @vitest-environment jsdom
// Watching a print (#61): progress, time left and finish time, the camera
// for members, and deliberately no way to pause or stop it.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import type { TowerPrinter } from '../generated/TowerPrinter';
import Watch from './Watch.svelte';

const NOW = new Date('2026-11-18T14:00:00');

function printing(camera: boolean): TowerPrinter {
  return {
    id: 'p1',
    name: 'Voron 2.4',
    state: {
      status: 'printing',
      progress: 0.45,
      layer: { current: 40, total: 120 },
      seconds_left: 30 * 60,
      job: { name: 'benchy.gcode', owner: 'Sam Lee' },
      error: null,
      held: false,
      position: null,
    },
    watched: true,
    materials: [],
    training: null,
    camera,
    on_bed: null, line: null, drawing: null,
  };
}

describe('watching a print', () => {
  afterEach(cleanup);

  it('shows its progress, time left and when it finishes', () => {
    const r = render(Watch, { printer: printing(false), now: NOW, signedIn: false });
    expect(r.getByRole('heading', { name: 'Voron 2.4' })).toBeTruthy();
    expect(r.getByTestId('watch-left').textContent).toContain('30 min left');
    expect(r.getByTestId('watch-right').textContent).toBe('done about 2:30 PM');
    expect(r.getByRole('progressbar')).toBeTruthy();
    // Whose print and what, marked so a feedback screenshot never shows it.
    const job = r.getByText(/benchy/);
    expect(job.getAttribute('data-sensitive')).toBe('file');
  });

  it('draws the print as it builds, when POP has its drawing, and not otherwise (#95)', () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response('none', { status: 404 })));
    const none = render(Watch, { printer: printing(false), now: NOW, signedIn: false });
    expect(none.queryByTestId('print-drawing')).toBeNull();
    cleanup();
    const r = render(Watch, { printer: { ...printing(false), drawing: { layer: 3, layers: 10, fraction: 0.5, nozzle: null, approximate: false, stopped: false } }, now: NOW, signedIn: false });
    expect(r.getByTestId('print-drawing').dataset.layer).toBe('3');
    vi.unstubAllGlobals();
  });

  it('has no way to pause, stop or change the print: watching is remote', () => {
    for (const signedIn of [false, true]) {
      const r = render(Watch, { printer: printing(true), now: NOW, signedIn });
      const controls = r
        .queryAllByRole('button')
        .map((b) => b.textContent?.trim().toLowerCase() ?? '')
        .filter((t) => /pause|stop|resume|cancel|abort|start/.test(t));
      expect(controls).toEqual([]);
      cleanup();
    }
  });

  it('shows the camera to members, through POP, marked as a camera', () => {
    const r = render(Watch, { printer: printing(true), now: NOW, signedIn: true });
    // jsdom plays no video, so the camera is watched as MJPEG.
    const img = r.getByAltText('The printer’s camera, live');
    expect(img.getAttribute('src')).toBe('/api/printers/p1/camera/mjpeg');
    expect(img.getAttribute('data-sensitive')).toBe('camera');
  });

  it('asks someone not signed in to sign in for the camera', () => {
    const r = render(Watch, { printer: printing(true), now: NOW, signedIn: false });
    expect(r.getByTestId('camera').getAttribute('data-showing')).toBe('sign_in');
    expect(r.queryByAltText('The printer’s camera, live')).toBeNull();
    expect(within(r.getByTestId('camera')).getByRole('button', { name: 'Sign in' })).toBeTruthy();
  });

  it('shows no camera for a printer that has none', () => {
    const r = render(Watch, { printer: printing(false), now: NOW, signedIn: true });
    expect(r.queryByTestId('camera')).toBeNull();
  });

  it('says so when the tower has no such printer', () => {
    const r = render(Watch, { printer: null, now: NOW, signedIn: true });
    expect(r.getByRole('heading', { name: 'Not on the tower' })).toBeTruthy();
  });

  describe('something looks wrong', () => {
    afterEach(() => vi.unstubAllGlobals());

    function answering(status: number, body: unknown) {
      const asked: { url: string; body: unknown }[] = [];
      vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string, init?: RequestInit) => {
          asked.push({ url, body: init?.body ? JSON.parse(String(init.body)) : null });
          return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
        }),
      );
      return asked;
    }

    it('tells the space, with a note, and says so', async () => {
      const asked = answering(202, { told: true });
      const r = render(Watch, { printer: printing(false), now: NOW, signedIn: true });
      await fireEvent.click(r.getByRole('button', { name: 'Something looks wrong?' }));
      await fireEvent.input(r.getByLabelText(/What looks wrong/), { target: { value: 'smoke' } });
      await fireEvent.click(r.getByRole('button', { name: 'Tell the space' }));
      await waitFor(() => expect(r.getByTestId('reported').textContent).toContain('Told the group chat'));
      expect(asked).toEqual([{ url: '/api/printers/p1/report', body: { note: 'smoke' } }]);
    });

    it('says when the group chat already knows', async () => {
      answering(202, { told: false });
      const r = render(Watch, { printer: printing(false), now: NOW, signedIn: true });
      await fireEvent.click(r.getByRole('button', { name: 'Something looks wrong?' }));
      await fireEvent.click(r.getByRole('button', { name: 'Tell the space' }));
      await waitFor(() => expect(r.getByTestId('reported').textContent).toContain('already knows'));
    });

    it('says why, in POP’s words, when it could not', async () => {
      answering(409, { error: 'the group chat isn’t set up yet: an admin adds its Discord webhook' });
      const r = render(Watch, { printer: printing(false), now: NOW, signedIn: true });
      await fireEvent.click(r.getByRole('button', { name: 'Something looks wrong?' }));
      await fireEvent.click(r.getByRole('button', { name: 'Tell the space' }));
      await waitFor(() => expect(r.getByRole('alert').textContent).toContain('isn’t set up yet'));
    });

    it('asks someone not signed in to sign in first', () => {
      const r = render(Watch, { printer: printing(false), now: NOW, signedIn: false });
      expect(r.queryByRole('button', { name: 'Something looks wrong?' })).toBeNull();
      const report = within(r.getByRole('region', { name: 'Something looks wrong?' }));
      expect(report.getByRole('button', { name: 'Sign in' })).toBeTruthy();
    });
  });
});

describe('waiting in line (#46)', () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  function pop() {
    const asked: { method: string; url: string }[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string, init: RequestInit = {}) => {
        asked.push({ method: init.method ?? 'GET', url });
        if (init.method === 'POST') return new Response(JSON.stringify({ place: 2 }), { status: 200 });
        return new Response(null, { status: 204 });
      }),
    );
    return asked;
  }

  it('says who waits, and lets a member join and leave the line', async () => {
    const asked = pop();
    const p = { ...printing(false), line: { waiting: 1, turn: { owner: 'Sam Lee', until: 1 } } };
    const r = render(Watch, { printer: p, now: NOW, signedIn: true });
    expect(r.getByTestId('line').textContent).toBe('Sam’s turn · 1 in line');
    await fireEvent.click(r.getByRole('button', { name: 'Join the line' }));
    await waitFor(() => expect(r.getByTestId('place').textContent).toContain('You’re number 2 in line.'));
    await fireEvent.click(r.getByRole('button', { name: 'Leave the line' }));
    await waitFor(() => expect(r.getByRole('button', { name: 'Join the line' })).toBeTruthy());
    expect(asked).toEqual([
      { method: 'POST', url: '/api/printers/p1/line' },
      { method: 'DELETE', url: '/api/printers/p1/line' },
    ]);
  });

  it('asks someone not signed in to sign in, and offers no line for a free printer', async () => {
    pop();
    const r = render(Watch, { printer: printing(false), now: NOW, signedIn: false });
    expect(r.queryByRole('button', { name: 'Join the line' })).toBeNull();
    expect(r.getByText(/to join its line/)).toBeTruthy();
    cleanup();
    const idle: TowerPrinter = { ...printing(false), state: { ...printing(false).state, status: 'idle', job: null, progress: null } };
    const s = render(Watch, { printer: idle, now: NOW, signedIn: true });
    expect(s.queryByRole('button', { name: 'Join the line' })).toBeNull();
  });
});
