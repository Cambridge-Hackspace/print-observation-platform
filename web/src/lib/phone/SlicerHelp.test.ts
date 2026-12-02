// @vitest-environment jsdom
// Adding POP to a slicer, step by step (#42).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { readFileSync } from 'node:fs';
import SlicerHelp from './SlicerHelp.svelte';
import { SLICERS } from './slicers';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const ADDRESS = 'https://pop.example.org';

/** The steps as read, one string a step. */
const steps = (r: { getByTestId: (id: string) => HTMLElement }) =>
  [...r.getByTestId('steps').querySelectorAll('li')].map((li) => li.textContent!.replace(/\s+/g, ' ').trim());

describe('adding POP to your slicer', () => {
  // The host types written out here, not read from slicers.ts: what each
  // slicer calls the type that speaks OctoPrint, which POP answers as.
  it('walks OrcaSlicer through, with POP’s address in place', () => {
    const r = render(SlicerHelp, { address: ADDRESS });
    expect((r.getByLabelText('OrcaSlicer') as HTMLInputElement).checked).toBe(true);
    const s = steps(r);
    expect(s[0]).toBe('Make a key above, named for this slicer, and copy it.');
    expect(s).toContain('Set Host Type to Octo/Klipper.');
    expect(s).toContain(`In Hostname, IP or URL, enter ${ADDRESS}.`);
    expect(s).toContain('In API Key / Password, paste your key.');
    // As OrcaSlicer 2.5 has it: Slice plate, then Print.
    expect(s.at(-1)).toContain('slice it with Slice plate, then click Print and Upload.');
    expect(r.getByTestId('address').textContent).toBe(ADDRESS);
  });

  it('walks PrusaSlicer through when it is chosen', async () => {
    const r = render(SlicerHelp, { address: ADDRESS });
    await fireEvent.click(r.getByLabelText('PrusaSlicer'));
    const s = steps(r);
    // A Prusa printer's host type starts as PrusaLink, which POP isn't.
    expect(s).toContain('Set Host Type to OctoPrint. It starts as PrusaLink.');
    expect(s).toContain(`In Hostname, IP or URL, enter ${ADDRESS}.`);
    expect(s.join(' ')).toContain('Add physical printer');
    expect(s.join(' ')).not.toContain('Octo/Klipper');
    expect(s.at(-1)).toContain('the button with a G and an arrow, beside Export G-code');
  });

  it('copies the address, and says so when it can’t', async () => {
    const writeText = vi.fn(async () => {});
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const r = render(SlicerHelp, { address: ADDRESS });
    await fireEvent.click(r.getByRole('button', { name: 'Copy' }));
    expect(writeText).toHaveBeenCalledWith(ADDRESS);
    await waitFor(() => expect(r.getByRole('button', { name: 'Copied' })).toBeTruthy());
    cleanup();

    vi.stubGlobal('navigator', { clipboard: { writeText: vi.fn(async () => Promise.reject(new Error('denied'))) } });
    const r2 = render(SlicerHelp, { address: ADDRESS });
    await fireEvent.click(r2.getByRole('button', { name: 'Copy' }));
    await waitFor(() => expect(r2.getByRole('alert').textContent).toContain('copy it by hand'));
    expect(r2.queryByRole('button', { name: 'Copied' })).toBeNull();
  });
});

describe('the screenshots', () => {
  // Each is read from the web app's public files, as POP serves them: a
  // screenshot named but missing, or not the size it says, fails here.
  const png = (src: string) => {
    const b = readFileSync(`public${src}`);
    expect(b.subarray(1, 4).toString(), src).toBe('PNG');
    return { width: b.readUInt32BE(16), height: b.readUInt32BE(20) };
  };

  it('are each there, the size they say, and described', () => {
    for (const s of SLICERS) {
      const all = Object.values(s.shots).flat();
      expect(all.length, s.name).toBe(5);
      for (const shot of all) {
        expect(png(shot.src), shot.src).toEqual({ width: shot.width, height: shot.height });
        expect(shot.alt.length, shot.src).toBeGreaterThan(20);
      }
    }
  });

  it('are shown with the steps, for the slicer chosen', async () => {
    const r = render(SlicerHelp, { address: ADDRESS });
    const shown = () => [...r.getByTestId('steps').querySelectorAll('img')].map((i) => i.getAttribute('src'));
    expect(shown()).toEqual([
      '/help/slicers/orcaslicer-1-connection.png',
      '/help/slicers/orcaslicer-2-octo-klipper-address-key.png',
      '/help/slicers/orcaslicer-3-test.png',
      '/help/slicers/orcaslicer-4-print.png',
      '/help/slicers/orcaslicer-5-upload.png',
    ]);
    await fireEvent.click(r.getByLabelText('PrusaSlicer'));
    expect(shown()).toEqual([
      '/help/slicers/prusaslicer-1-add-physical-printer.png',
      '/help/slicers/prusaslicer-2-octoprint-address-key.png',
      '/help/slicers/prusaslicer-3-test.png',
      '/help/slicers/prusaslicer-4-send-button.png',
      '/help/slicers/prusaslicer-5-upload.png',
    ]);
    // Each with what it shows, for a screen reader.
    for (const img of r.getByTestId('steps').querySelectorAll('img')) expect(img.getAttribute('alt')).toBeTruthy();
  });
});
