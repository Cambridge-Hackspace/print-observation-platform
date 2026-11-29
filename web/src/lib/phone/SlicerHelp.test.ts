// @vitest-environment jsdom
// Adding POP to a slicer, step by step (#42).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import SlicerHelp from './SlicerHelp.svelte';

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
    expect(s.at(-1)).toContain('Print plate');
    expect(r.getByTestId('address').textContent).toBe(ADDRESS);
  });

  it('walks PrusaSlicer through when it is chosen', async () => {
    const r = render(SlicerHelp, { address: ADDRESS });
    await fireEvent.click(r.getByLabelText('PrusaSlicer'));
    const s = steps(r);
    expect(s).toContain('Set Host Type to OctoPrint.');
    expect(s).toContain(`In Hostname, IP or URL, enter ${ADDRESS}.`);
    expect(s.join(' ')).toContain('Add physical printer');
    expect(s.join(' ')).not.toContain('Octo/Klipper');
    expect(s.at(-1)).toContain('Send to printer');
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
