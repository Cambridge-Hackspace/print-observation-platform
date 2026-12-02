// @vitest-environment jsdom
// "Weigh a spool back in" (#79), against a stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import WeighView from './WeighView.svelte';

const spool = (id: string, name: string, grams: number, tare: number | null) => ({
  id,
  name,
  material: 'PLA',
  color: name.split(' ').pop(),
  brand: null,
  bought: null,
  swatch: null,
  tare,
  grams,
  running_low: false,
});
const SHELF = { spools: [spool('s-coral', 'PLA Coral', 680, 250), spool('s-black', 'PLA Black', 950, null)], unweighed: [], live: true, error: null };

function pop(answer: () => Response) {
  const asked: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      asked.push({ method, url, body: typeof init.body === 'string' ? JSON.parse(init.body) : null });
      if (url === '/api/filament') return new Response(JSON.stringify(SHELF), { status: 200 });
      if (method === 'POST') return answer();
      return new Response(JSON.stringify({ error: 'no such route' }), { status: 404 });
    }),
  );
  return asked;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

/** Press each of `keys` on the keypad. */
async function type(button: (name: string) => HTMLElement, keys: string) {
  for (const k of keys) await fireEvent.click(button(k));
}

describe('weighing a spool back in', () => {
  it('takes the empty spool off a spool weighed on its reel, and tells BAM!', async () => {
    const asked = pop(() => new Response(JSON.stringify({ ...spool('s-coral', 'PLA Coral', 655, 250) }), { status: 200 }));
    const r = render(WeighView, { onback: vi.fn() });
    const coral = await waitFor(() => r.getAllByTestId('weigh-spool')[0] as HTMLElement);
    expect(coral.textContent).toContain('was 680 g');
    await fireEvent.click(coral);
    // On its reel by default, since BAM! says what it weighs empty.
    const reel = r.getByRole('checkbox') as HTMLInputElement;
    expect(reel.checked).toBe(true);
    expect(r.getByRole('button', { name: 'Weigh it in' }).hasAttribute('disabled')).toBe(true);
    await type((n) => r.getByRole('button', { name: n }), '9051');
    await fireEvent.click(r.getByRole('button', { name: 'Delete' }));
    expect(r.getByTestId('reading').textContent).toBe('905 g');
    expect(r.getByTestId('net').textContent).toContain('That’s 655 g of filament.');
    await fireEvent.click(r.getByRole('button', { name: 'Weigh it in' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('PLA Coral is 655 g. BAM! has it.'));
    expect(asked.filter((a) => a.method === 'POST')).toEqual([
      { method: 'POST', url: '/api/filament/s-coral/weigh', body: { grams: 905, with_spool: true } },
    ]);
    // Back to the list, for the next spool.
    expect(r.getAllByTestId('weigh-spool')).toHaveLength(2);
  });

  it('weighs the filament alone where BAM! doesn’t say what the spool weighs empty', async () => {
    const asked = pop(() => new Response(JSON.stringify(spool('s-black', 'PLA Black', 300, null)), { status: 200 }));
    const r = render(WeighView, { onback: vi.fn() });
    await fireEvent.click(await waitFor(() => r.getAllByTestId('weigh-spool')[1] as HTMLElement));
    const reel = r.getByRole('checkbox') as HTMLInputElement;
    expect(reel.checked).toBe(false);
    expect(reel.disabled).toBe(true);
    expect(r.getByText(/doesn’t say what this spool weighs empty/)).toBeTruthy();
    await type((n) => r.getByRole('button', { name: n }), '300');
    await fireEvent.click(r.getByRole('button', { name: 'Weigh it in' }));
    await waitFor(() => expect(asked.some((a) => a.method === 'POST')).toBe(true));
    expect(asked.find((a) => a.method === 'POST')!.body).toEqual({ grams: 300, with_spool: false });
  });

  it('won’t weigh in less than the empty spool, and says why BAM! wasn’t told', async () => {
    const asked = pop(() => new Response(JSON.stringify({ error: 'BAM! wasn’t told, so weigh it again in a moment' }), { status: 502 }));
    const r = render(WeighView, { onback: vi.fn() });
    await fireEvent.click(await waitFor(() => r.getAllByTestId('weigh-spool')[0] as HTMLElement));
    await type((n) => r.getByRole('button', { name: n }), '200');
    expect(r.getByTestId('net').textContent).toContain('less than the empty spool weighs');
    expect(r.getByRole('button', { name: 'Weigh it in' }).hasAttribute('disabled')).toBe(true);
    await type((n) => r.getByRole('button', { name: n }), '0');
    await fireEvent.click(r.getByRole('button', { name: 'Weigh it in' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toContain('weigh it again'));
    expect(asked.filter((a) => a.method === 'POST')).toHaveLength(1);
  });

  it('goes back to the list, then to the shelf', async () => {
    pop(() => new Response('{}', { status: 200 }));
    const onback = vi.fn();
    const r = render(WeighView, { onback });
    await fireEvent.click(await waitFor(() => r.getAllByTestId('weigh-spool')[0] as HTMLElement));
    await fireEvent.click(r.getByRole('button', { name: 'Back to the shelf' }));
    expect(r.getAllByTestId('weigh-spool')).toHaveLength(2);
    expect(onback).not.toHaveBeenCalled();
    await fireEvent.click(r.getByRole('button', { name: 'Back to the shelf' }));
    expect(onback).toHaveBeenCalledOnce();
  });
});
