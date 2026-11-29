// @vitest-environment jsdom
// The desk's settings (#89).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import Settings from './Settings.svelte';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function pop() {
  const state: Record<string, { value: string; on_desk: boolean }> = {
    'kiosk.idle_secs': { value: '90', on_desk: false },
    'kiosk.turn_hold_secs': { value: '300', on_desk: false },
    'kiosk.bed_cleared_by': { value: 'member', on_desk: false },
  };
  const file: Record<string, string> = { 'kiosk.idle_secs': '90', 'kiosk.turn_hold_secs': '300', 'kiosk.bed_cleared_by': 'member' };
  const puts: { url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      if (init.method === 'PUT') {
        const body = JSON.parse(String(init.body)) as { value: string | null };
        puts.push({ url, body });
        const key = url.split('/').pop()!;
        if (body.value === '5') return new Response(JSON.stringify({ error: 'How long a kiosk session lasts left alone: a number of seconds, 15 to 3600' }), { status: 400 });
        state[key] = body.value === null ? { value: file[key]!, on_desk: false } : { value: body.value, on_desk: true };
        return new Response(null, { status: 204 });
      }
      return new Response(
        JSON.stringify({
          idle_secs: state['kiosk.idle_secs'],
          turn_hold_secs: state['kiosk.turn_hold_secs'],
          bed_cleared_by: state['kiosk.bed_cleared_by'],
          adapters: { bam: true, go2rtc: false, sign_in: ['CS:S'], cards: true, training: 'css', group_chat: false, feedback: false, messages: 'CS:S' },
        }),
        { status: 200 },
      );
    }),
  );
  return puts;
}

describe('the desk’s settings', () => {
  it('sets a kiosk setting over the file’s, and back', async () => {
    const puts = pop();
    const r = render(Settings);
    await waitFor(() => expect((r.getByLabelText(/Kiosk session/) as HTMLInputElement).value).toBe('90'));
    const idle = within(r.getByTestId('setting-kiosk.idle_secs'));
    expect(idle.getByText('From the configuration file')).toBeTruthy();
    await fireEvent.input(r.getByLabelText(/Kiosk session/), { target: { value: '45' } });
    await fireEvent.click(idle.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(idle.getByRole('button', { name: 'Use the file’s' })).toBeTruthy());
    await fireEvent.click(idle.getByRole('button', { name: 'Use the file’s' }));
    await waitFor(() => expect(idle.getByText('From the configuration file')).toBeTruthy());
    expect(puts).toEqual([
      { url: '/api/admin/settings/kiosk.idle_secs', body: { value: '45' } },
      { url: '/api/admin/settings/kiosk.idle_secs', body: { value: null } },
    ]);
    await fireEvent.change(r.getByLabelText(/Clearing a bed/), { target: { value: 'admin' } });
    await fireEvent.click(within(r.getByTestId('setting-kiosk.bed_cleared_by')).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(puts.at(-1)).toEqual({ url: '/api/admin/settings/kiosk.bed_cleared_by', body: { value: 'admin' } }));
  });

  it('shows POP’s refusal, and what each adapter is', async () => {
    pop();
    const r = render(Settings);
    await waitFor(() => expect(r.getByTestId('adapters')).toBeTruthy());
    const a = r.getByTestId('adapters').textContent!;
    expect(a).toContain('Printers (BAM!)set up');
    expect(a).toContain('Cameras (go2rtc)not set up');
    expect(a).toContain('Sign-inCS:S');
    expect(a).toContain('Trainingfrom CS:S');
    expect(a).toContain('Messages to membersthrough CS:S');
    await fireEvent.input(r.getByLabelText(/Kiosk session/), { target: { value: '5' } });
    await fireEvent.click(within(r.getByTestId('setting-kiosk.idle_secs')).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toBe('How long a kiosk session lasts left alone: a number of seconds, 15 to 3600'));
  });
});
