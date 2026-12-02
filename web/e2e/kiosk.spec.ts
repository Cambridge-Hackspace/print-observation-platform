import { readFileSync } from 'node:fs';
import { expect, test, type APIRequestContext, type Page, request as newRequest } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

// The kiosk (#59), in a real browser, against a POP with printers: its own
// `pop`, pointed at the fake BAM! and fake Moonraker printers that
// tools/web/e2e.sh starts (crates/pop-fakes). The other specs keep the POP
// with no BAM!, so their "no printers yet" stays true.
//
// Not covered here: the inactivity sign-out, because a kiosk has no session
// to sign out of until kiosk sessions exist (#12). The card reader is not
// built yet either.

const FLEET = process.env.POP_FLEET_URL;
const FAKES = process.env.POP_FAKES_URL;
test.use({ baseURL: FLEET });

/** Every fake printer, by name: its BAM! id. */
let printers: Record<string, string> = {};
let fakes: APIRequestContext;

/** Change a fake printer as Klipper would report it. */
async function set(name: string, objects: object) {
  const res = await fakes.post(`/printers/${encodeURIComponent(name)}`, { data: objects });
  expect(res.status(), `the fakes know ${name}`).toBe(204);
}

const STANDBY = {
  webhooks: { state: 'ready', state_message: 'Printer is ready' },
  print_stats: { state: 'standby', filename: '', message: '' },
  display_status: { progress: 0 },
};

function card(page: Page, name: string) {
  return page.getByTestId('printer').filter({ has: page.getByRole('heading', { name, exact: true }) });
}

async function live(page: Page) {
  await expect(page.getByTestId('tower')).toHaveAttribute('data-connection', 'live');
  await expect(page.getByTestId('printer')).toHaveCount(Object.keys(printers).length);
}

test.beforeAll(async ({ request }) => {
  expect(FLEET, 'tools/web/e2e.sh starts the POP with printers and sets POP_FLEET_URL').toBeTruthy();
  expect(FAKES, 'tools/web/e2e.sh starts the fakes and sets POP_FAKES_URL').toBeTruthy();
  fakes = await newRequest.newContext({ baseURL: FAKES });
  printers = await (await fakes.get('/printers')).json();
  expect(Object.keys(printers).length, 'enough printers that the tower has to scroll').toBeGreaterThanOrEqual(10);
  // Added at the space by an admin, as the desk does. The request comes from
  // this machine, so it is local.
  const password = process.env.POP_E2E_ADMIN_PASSWORD;
  const signedIn = await request.post('/api/session', { data: { username: 'e2e', password } });
  expect(signedIn.status()).toBe(200);
  for (const id of Object.values(printers)) {
    const added = await request.post(`/api/admin/printers/${id}/add`, { data: {} });
    expect([204, 409], `adding ${id}: ${await added.text()}`).toContain(added.status());
  }
});

test.beforeEach(async () => {
  for (const name of Object.keys(printers)) await set(name, STANDBY);
});

test.afterAll(async () => {
  await fakes.dispose();
});

test('the printers added at the space are on the tower, and change as the printers do', async ({ page }) => {
  await page.goto('/kiosk');
  await live(page);
  const voron = card(page, 'Voron 2.4');
  await expect(voron).toHaveAttribute('data-need', 'free');

  await set('Voron 2.4', {
    print_stats: { state: 'printing', filename: 'gear_housing.gcode' },
    display_status: { progress: 0.4 },
  });
  await expect(voron).toHaveAttribute('data-need', 'printing');
  // As people say it: without the .gcode (need.ts).
  await expect(voron).toContainText('gear_housing');
  await expect(voron.getByRole('progressbar')).toHaveAttribute('aria-valuenow', /^40/);

  await set('Voron 2.4', { print_stats: { state: 'complete' }, display_status: { progress: 1 } });
  await expect(voron).toHaveAttribute('data-need', 'done');
});

test('a finished print stays on the bed until someone clears it at the kiosk', async ({ page }) => {
  // #36 and #47, end to end: the printer goes back to standby by itself, and
  // the print is still on its bed until someone signed in says it is not.
  const signedIn = await page.request.post('/api/session', {
    data: { username: 'e2e', password: process.env.POP_E2E_ADMIN_PASSWORD },
  });
  expect(signedIn.status()).toBe(200);
  await page.goto('/kiosk');
  // Signed in, the kiosk opens on the member's own screen (#50).
  const home = page.getByTestId('member-home');
  await expect(home).toContainText('Nothing printing for you right now');
  let a11y = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(a11y.violations, JSON.stringify(a11y.violations, null, 1)).toEqual([]);
  await page.getByRole('button', { name: /Every printer/ }).click();
  await live(page);
  // And back to it from every printer.
  await page.getByRole('button', { name: 'Back to your prints' }).click();
  await expect(home).toBeVisible();
  await page.getByRole('button', { name: /Every printer/ }).click();
  await live(page);
  const voron = card(page, 'Voron 2.4');
  await set('Voron 2.4', { print_stats: { state: 'printing', filename: 'bed_test.gcode' }, display_status: { progress: 0.5 } });
  await expect(voron).toHaveAttribute('data-need', 'printing');
  await set('Voron 2.4', STANDBY);
  await expect(voron).toHaveAttribute('data-need', 'done');
  await expect(voron).toContainText('still on the bed');

  await page.getByRole('button', { name: "Clear Voron 2.4's bed" }).click();
  const bed = page.getByTestId('bed');
  await expect(bed).toContainText('bed_test is still on the bed.');
  a11y = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(a11y.violations, JSON.stringify(a11y.violations, null, 1)).toEqual([]);
  await page.getByRole('button', { name: 'I’ve cleared the bed' }).click();
  await expect(bed.getByRole('status')).toContainText('The Voron 2.4 is free for the next print.');
  await bed.getByRole('button', { name: 'Back to the printers' }).last().click();
  await expect(voron).toHaveAttribute('data-need', 'free');
  await page.request.delete('/api/session', { data: {} });
});

test('a member sends a print they uploaded to a printer at the kiosk, and sees it running', async ({ page }) => {
  // #41, #45, #50-#53 end to end: uploaded from the browser, chosen at the
  // kiosk, past what the checks say, sent to a fake Klipper printer, and
  // shown as theirs.
  const signedIn = await page.request.post('/api/session', {
    data: { username: 'e2e', password: process.env.POP_E2E_ADMIN_PASSWORD },
  });
  expect(signedIn.status()).toBe(200);
  // The fake fleet's printers are made like the recording's Voron, which
  // needs advanced training: an admin needs it as a member does (#17).
  const me = (await (await page.request.get('/api/me')).json()) as { id: number };
  const trained = await page.request.put(`/api/admin/users/${me.id}/training`, { data: { training: ['advanced'] } });
  expect(trained.status(), await trained.text()).toBe(200);
  const up = await page.request.post('/api/prints', {
    headers: { 'Content-Type': 'application/octet-stream', 'X-Filename': 'kiosk_test.gcode' },
    data: readFileSync('../crates/pop-gcode/tests/fixtures/prusaslicer-mk4s.gcode'),
  });
  expect(up.status(), await up.text()).toBe(201);
  await page.goto('/kiosk');
  await expect(page.getByTestId('member-home')).toBeVisible();
  await page.getByRole('button', { name: /Start a new print/ }).click();
  const waiting = page.getByTestId('waiting-print').filter({ hasText: 'kiosk_test' });
  await expect(waiting).toBeVisible();
  let a11y = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(a11y.violations, JSON.stringify(a11y.violations, null, 1)).toEqual([]);
  await waiting.getByRole('button', { name: 'Choose a printer' }).click();
  const choose = page.getByTestId('choose');
  await expect(choose).toBeVisible();
  // The first card is a free printer: the checks pass, or only warn.
  const first = page.getByTestId('choose-printer').first();
  await expect(first).toHaveAttribute('data-kind', /^(go|warn)$/);
  a11y = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(a11y.violations, JSON.stringify(a11y.violations, null, 1)).toEqual([]);
  const name = (await first.getByRole('heading').textContent())!;
  // What PLA Black 1 weighs in BAM! before (#78).
  const grams = async () => ((await (await fakes.get('/filament/black_1')).json()) as { grams: number }).grams;
  const before = await grams();
  if ((await first.getAttribute('data-kind')) === 'warn') {
    await first.getByRole('button', { name: 'Print here?' }).click();
    await first.getByRole('button', { name: 'Print here anyway' }).click();
  } else {
    await first.getByRole('button', { name: 'Print here' }).click();
  }
  // Which spool is on it: the print is PLA, so PLA spools are offered.
  const picker = page.getByTestId('spool-picker');
  await expect(picker.getByRole('heading')).toHaveText(`Which spool is on the ${name}?`);
  await expect(picker.getByTestId('spool').filter({ hasText: 'PETG' })).toHaveCount(0);
  a11y = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(a11y.violations, JSON.stringify(a11y.violations, null, 1)).toEqual([]);
  await picker.getByTestId('spool').filter({ hasText: 'PLA Black 1' }).click();
  await picker.getByRole('button', { name: 'Print from this spool' }).click();
  const mine = page.getByTestId('your-print');
  await expect(mine).toContainText(`Your print on ${name}`);
  await expect(mine).toContainText('kiosk_test');
  // Its 0.96 g, rounded up, was taken from the spool in BAM!.
  expect(await grams()).toBe(before - 1);
  // Drawn as it builds (#95), from where the printer is in its file: the
  // file's own layer marks, found here.
  const gcode = readFileSync('../crates/pop-gcode/tests/fixtures/prusaslicer-mk4s.gcode', 'latin1');
  const marks = [...gcode.matchAll(/^;LAYER_CHANGE/gm)].map((m) => Buffer.byteLength(gcode.slice(0, m.index), 'latin1'));
  expect(marks).toHaveLength(10);
  const drawing = mine.getByTestId('print-drawing');
  for (const layer of [2, 6]) {
    await set(name, { virtual_sdcard: { file_position: marks[layer]! + 40, progress: layer / 10 } });
    await expect(drawing).toHaveAttribute('data-layer', String(layer));
    await expect(drawing).toHaveAttribute('data-stopped', 'false');
  }
  // Drawn by the browser, not left as the still picture.
  await expect(drawing.locator('canvas')).toBeVisible();
  await expect(drawing).not.toHaveAttribute('data-renderer', 'none');
  // When it stops, the drawing stops too, where it was.
  await set(name, { print_stats: { state: 'paused' } });
  await expect(drawing).toHaveAttribute('data-stopped', 'true');
  await expect(drawing).toHaveAttribute('data-layer', '6');
  await set(name, { print_stats: { state: 'printing' } });
  // On the tower too, named as theirs.
  await page.getByRole('button', { name: /Every printer/ }).click();
  await expect(card(page, name)).toHaveAttribute('data-need', 'printing');
  await expect(card(page, name)).toContainText('E2E’s kiosk_test');
  await page.request.put(`/api/admin/users/${me.id}/training`, { data: { training: [] } });
  await page.request.delete('/api/session', { data: {} });
});

test('a printer that needs a hand says what to do, and the tower comes back', async ({ page }) => {
  await page.clock.install();
  await page.goto('/kiosk');
  await live(page);
  await set('Bench 01', {
    print_stats: {
      state: 'error',
      filename: 'bracket.gcode',
      message: 'Heater extruder not heating at expected rate',
    },
  });
  const bench = card(page, 'Bench 01');
  await expect(bench).toHaveAttribute('data-need', 'needs_hand');

  // Asked for, and sent back by hand.
  await page.getByRole('button', { name: 'See what Bench 01 needs' }).click();
  const hand = page.getByTestId('hand');
  await expect(hand).toBeVisible();
  await expect(page.getByTestId('cause')).toContainText('extruder heater');
  await page.getByRole('button', { name: 'Back to the printers' }).first().click();
  await expect(hand).toBeHidden();
  await expect(bench).toBeVisible();

  // Left alone, it goes back by itself after two minutes, and not before.
  await page.getByRole('button', { name: 'See what Bench 01 needs' }).click();
  await expect(hand).toBeVisible();
  await page.clock.runFor(110_000);
  await expect(hand).toBeVisible();
  await page.clock.runFor(15_000);
  await expect(hand).toBeHidden();
  await expect(page.getByTestId('printers')).toBeVisible();
});

test('the tower with printers, and what a printer needs, pass an accessibility check', async ({ page }) => {
  await page.goto('/kiosk');
  await live(page);
  await set('Voron 2.4', {
    print_stats: { state: 'printing', filename: 'gear_housing.gcode' },
    display_status: { progress: 0.4 },
  });
  await set('Bench 01', { print_stats: { state: 'error', filename: 'bracket.gcode', message: 'Heater extruder not heating at expected rate' } });
  await expect(card(page, 'Bench 01')).toHaveAttribute('data-need', 'needs_hand');
  const tower = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(tower.violations, JSON.stringify(tower.violations, null, 1)).toEqual([]);

  await page.getByRole('button', { name: 'See what Bench 01 needs' }).click();
  await expect(page.getByTestId('hand')).toBeVisible();
  const hand = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(hand.violations, JSON.stringify(hand.violations, null, 1)).toEqual([]);
});

/** The printer list's scroll position and size. */
async function scroll(page: Page) {
  return page.getByTestId('printers').evaluate((el) => ({
    top: el.scrollTop,
    height: el.clientHeight,
    bottom: el.scrollHeight - el.clientHeight,
  }));
}

test('left alone for thirty seconds, the tower scrolls through the printers, slowly', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.clock.install();
  await page.goto('/kiosk');
  await live(page);
  const start = await scroll(page);
  expect(start.bottom, 'more printers than fit, so there is something to scroll').toBeGreaterThan(0);
  expect(start.top).toBe(0);

  await page.clock.runFor(29_000);
  expect((await scroll(page)).top, 'not before thirty seconds').toBe(0);
  await page.clock.runFor(2_000);
  const moving = await scroll(page);
  expect(moving.top, 'moving').toBeGreaterThan(0);
  expect(moving.top, 'slowly, not a screenful at once').toBeLessThan(moving.height / 2);
});

test('with reduced motion, the tower moves a screenful at a time instead', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.clock.install();
  await page.goto('/kiosk');
  await live(page);
  const start = await scroll(page);
  expect(start.bottom).toBeGreaterThan(0);

  await page.clock.runFor(29_000);
  expect((await scroll(page)).top).toBe(0);
  await page.clock.runFor(2_000);
  const jumped = await scroll(page);
  expect(jumped.top, 'one screenful, in one step').toBeCloseTo(Math.min(start.bottom, start.height), 0);
  // And it rests there before the next.
  await page.clock.runFor(3_000);
  expect((await scroll(page)).top).toBeCloseTo(jumped.top, 0);
});
