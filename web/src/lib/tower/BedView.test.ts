// @vitest-environment jsdom
// "Is the bed clear?" at the kiosk (#47), from a given printer, against a
// stand-in POP.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import BedView from './BedView.svelte';
import type { SessionInfo } from '../generated/SessionInfo';
import type { TowerPrinter } from '../generated/TowerPrinter';

const voron = (on: boolean): TowerPrinter => ({
  id: 'id voron',
  name: 'Voron 2.4',
  state: { status: 'idle', progress: null, layer: null, seconds_left: null, job: null, error: null, held: false, position: null },
  watched: true,
  materials: [],
  training: null,
  camera: false,
  on_bed: on ? { job: { name: 'gear_housing.gcode', owner: 'Sam Lee' }, since: 1 } : null,
  line: null, drawing: null,
});

const GRACE: SessionInfo = { user: { id: 3, username: 'grace', name: 'Grace H', role: 'member' }, idle_secs: 90 };

function pop(answer: Response) {
  const calls: { method: string; url: string; type: string | undefined }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      calls.push({ method: init.method ?? 'GET', url, type: (init.headers as Record<string, string>)?.['Content-Type'] });
      return answer.clone();
    }),
  );
  return calls;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('the kiosk’s bed', () => {
  it('says what is on it, and a member signed in says it is cleared', async () => {
    const calls = pop(new Response(null, { status: 204 }));
    const onback = vi.fn();
    const r = render(BedView, { printer: voron(true), session: GRACE, onback, onsignin: vi.fn() });
    expect(r.getByRole('heading', { level: 1 }).textContent).toContain('Voron 2.4: is the bed clear?');
    expect(r.getByTestId('bed').textContent).toContain('Sam’s gear_housing is still on the bed.');
    await fireEvent.click(r.getByRole('button', { name: 'I’ve cleared the bed' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toContain('Thanks. The Voron 2.4 is free for the next print.'));
    expect(calls).toEqual([{ method: 'POST', url: '/api/printers/id%20voron/bed-cleared', type: 'application/json' }]);
    expect(onback).not.toHaveBeenCalled();
  });

  it('asks someone not signed in to sign in, and asks POP nothing', async () => {
    const calls = pop(new Response(null, { status: 204 }));
    const onsignin = vi.fn();
    const r = render(BedView, { printer: voron(true), session: null, onback: vi.fn(), onsignin });
    expect(r.queryByRole('button', { name: 'I’ve cleared the bed' })).toBeNull();
    await fireEvent.click(r.getByRole('button', { name: 'Sign in to say it’s clear' }));
    expect(onsignin).toHaveBeenCalled();
    expect(calls).toEqual([]);
  });

  it('shows POP’s refusal in its own words, and keeps the button', async () => {
    pop(new Response(JSON.stringify({ error: 'Here, only an admin can say a bed is cleared. Ask one to check it.' }), { status: 403 }));
    const r = render(BedView, { printer: voron(true), session: GRACE, onback: vi.fn(), onsignin: vi.fn() });
    await fireEvent.click(r.getByRole('button', { name: 'I’ve cleared the bed' }));
    await waitFor(() => expect(r.getByRole('alert').textContent).toBe('Here, only an admin can say a bed is cleared. Ask one to check it.'));
    expect(r.getByRole('button', { name: 'I’ve cleared the bed' })).toBeTruthy();
  });

  it('says a bed is clear once it is, as the live stream has it', async () => {
    pop(new Response(null, { status: 204 }));
    const r = render(BedView, { printer: voron(false), session: GRACE, onback: vi.fn(), onsignin: vi.fn() });
    expect(r.getByRole('heading', { level: 1 }).textContent).toContain('Voron 2.4’s bed is clear');
    expect(r.queryByRole('button', { name: 'I’ve cleared the bed' })).toBeNull();
  });
});
