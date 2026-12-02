// @vitest-environment jsdom
// The print as it builds (#95), as a screen shows it. jsdom has neither
// WebGL nor a 2D canvas, so this is what the component fetches, when, and
// says: what it draws is the browser's (e2e/kiosk.spec.ts).
import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, waitFor } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import PrintDrawing from './PrintDrawing.svelte';
import type { DrawingNow } from '../generated/DrawingNow';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

// jsdom's import.meta.url is not a file's: from the web app's root.
const bytes = readFileSync('src/lib/drawing/fixtures/orcaslicer-ender3v2.drawing');
const NOW: DrawingNow = { layer: 4, layers: 10, fraction: 0.5, nozzle: [110, 112], approximate: false, stopped: false };
const still = createRawSnippet(() => ({ render: () => '<span data-testid="still">the printer</span>' }));

function serve(status = 200) {
  const asked: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      asked.push(url);
      return status === 200 ? new Response(bytes, { status }) : new Response('none', { status });
    }),
  );
  return asked;
}

describe('the print as it builds', () => {
  it('fetches its print’s drawing once, and says where the printer is on it', async () => {
    const asked = serve();
    const r = render(PrintDrawing, { printer: 'id/1', now: NOW, fallback: still });
    // Until it arrives, the still drawing.
    expect(r.getByTestId('still')).toBeTruthy();
    await waitFor(() => expect(r.container.querySelector('canvas')).not.toBeNull());
    expect(r.queryByTestId('still')).toBeNull();
    const fig = r.getByTestId('print-drawing');
    expect(fig.dataset.layer).toBe('4');
    expect(fig.dataset.renderer).toBe('2d');
    expect(fig.textContent).toContain('On layer 5 of 10, 50% through it.');
    // It moves on without fetching again.
    await r.rerender({ printer: 'id/1', now: { ...NOW, layer: 6, fraction: 0.1 }, fallback: still });
    expect(fig.dataset.layer).toBe('6');
    expect(fig.dataset.fraction).toBe('0.10');
    // Another print, another drawing.
    await r.rerender({ printer: 'id/1', now: { ...NOW, layers: 12 }, fallback: still });
    await waitFor(() => expect(asked).toHaveLength(2));
    expect(asked[0]).toBe('/api/printers/id%2F1/drawing');
  });

  it('keeps the still drawing for a print POP has no drawing of', async () => {
    const asked = serve(404);
    const r = render(PrintDrawing, { printer: 'p', now: NOW, fallback: still });
    await waitFor(() => expect(asked).toHaveLength(1));
    await new Promise((ok) => setTimeout(ok, 20));
    expect(r.getByTestId('still')).toBeTruthy();
    expect(r.container.querySelector('canvas')).toBeNull();
  });

  it('says when it is only about there, and when it has stopped', async () => {
    serve();
    const r = render(PrintDrawing, { printer: 'p', now: { ...NOW, approximate: true }, fallback: still });
    expect(r.getByTestId('print-drawing').textContent).toContain('About here');
    await r.rerender({ printer: 'p', now: { ...NOW, approximate: true, stopped: true }, fallback: still });
    const fig = r.getByTestId('print-drawing');
    expect(fig.dataset.stopped).toBe('true');
    expect(fig.classList.contains('stopped')).toBe(true);
    expect(fig.textContent).toContain('Stopped on layer 5 of 10.');
    expect(fig.textContent).not.toContain('About here');
  });
});

describe('a drawing from elsewhere', () => {
  it('is fetched from where it is given, not from the printer (the bench)', async () => {
    const asked = serve();
    const r = render(PrintDrawing, { printer: 'bench', now: NOW, src: '/bench/cylinder-300.drawing' });
    await waitFor(() => expect(r.container.querySelector('canvas')).not.toBeNull());
    expect(asked).toEqual(['/bench/cylinder-300.drawing']);
  });
});
