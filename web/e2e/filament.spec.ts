import { createPrivateKey, sign } from 'node:crypto';
import { expect, test, type APIRequestContext, request as newRequest } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

// The filament on the shelf (#77), in a real browser, against the POP with
// printers that tools/web/e2e.sh starts: its BAM! is the fake serving a real
// BAM! v0.20.1's filament (crates/pop-fakes), and POP follows it live.

const FLEET = process.env.POP_FLEET_URL;
const FAKES = process.env.POP_FAKES_URL;
test.use({ baseURL: FLEET });

let fakes: APIRequestContext;

/** Set a spool's weight in BAM!, by the recording's name for it. */
async function weigh(name: string, grams: number) {
  const res = await fakes.post(`/filament/${encodeURIComponent(name)}`, { data: { grams } });
  expect(res.status(), `the fakes know ${name}`).toBe(204);
}

test.beforeAll(async () => {
  expect(FLEET, 'tools/web/e2e.sh starts the POP with printers and sets POP_FLEET_URL').toBeTruthy();
  expect(FAKES, 'tools/web/e2e.sh starts the fakes and sets POP_FAKES_URL').toBeTruthy();
  fakes = await newRequest.newContext({ baseURL: FAKES });
});

test.afterAll(async () => {
  await fakes.dispose();
});

test('the tower opens the filament on the shelf, and it changes as BAM! does', async ({ page }) => {
  await weigh('coral', 680);
  await page.goto('/kiosk');
  await expect(page.getByTestId('tower')).toHaveAttribute('data-connection', 'live');
  await page.getByRole('button', { name: 'Filament' }).click();
  await expect(page.getByRole('heading', { name: 'On the shelf' })).toBeVisible();

  const pla = page.getByRole('region', { name: 'PLA' });
  const coral = pla.getByTestId('shelf-color').filter({ hasText: 'Coral' });
  await expect(coral).toContainText('680 g');
  await expect(coral).toContainText('Bought together');
  // The Silk subcategory's spool is on the shelf too.
  await expect(pla.getByTestId('shelf-color').filter({ hasText: 'Gold' })).toContainText('500 g');
  // A spool weighed in metres, and a spool holder, are not filament POP shows.
  await expect(page.getByTestId('shelf')).not.toContainText('Red');
  // Beside it, what members ask for (#57): this browser is no enrolled
  // kiosk, so, signed out, it is a stranger here, and is told to sign in.
  await expect(page.getByTestId('shelf-requests').getByRole('heading', { name: 'Members are asking for' })).toBeVisible();

  const a11y = await new AxeBuilder({ page }).analyze();
  // Each by rule and where, so a failure says which element.
  expect(a11y.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);

  // A print uses some, in BAM!: the shelf says so without a reload.
  await weigh('coral', 512);
  await expect(coral).toContainText('512 g');

  await page.getByRole('button', { name: 'Back to the printers' }).click();
  await expect(page.getByTestId('tower')).toBeVisible();
});

test('a spool weighed back in at the tower tells BAM! what is on it', async ({ page }) => {
  // #79 end to end: signed in at the kiosk, from the shelf, on the keypad.
  const signedIn = await page.request.post('/api/session', {
    data: { username: 'e2e', password: process.env.POP_E2E_ADMIN_PASSWORD },
  });
  expect(signedIn.status()).toBe(200);
  await weigh('black_2', 140);
  await page.goto('/kiosk');
  // From the member's own screen: the signed-in bar covers the tower's.
  await page.getByRole('button', { name: /^Filament/ }).click();
  // Signed in: what members ask for, the wishlist to chip in on, and asking
  // on the tower's keyboard (#57).
  const asking = page.getByTestId('shelf-requests');
  await expect(asking.getByTestId('wishlist').getByRole('img')).toHaveAttribute('data-text', 'https://throne.com/pop-e2e');
  await expect(asking.getByRole('button', { name: 'Ask for a color' })).toBeVisible();
  await page.getByRole('button', { name: 'Weigh a spool back in' }).click();
  await page.getByTestId('weigh-spool').filter({ hasText: 'PLA Black 2' }).click();
  // BAM! doesn't say what it weighs empty: the filament alone.
  for (const k of '612') await page.getByRole('button', { name: k, exact: true }).click();
  await expect(page.getByTestId('net')).toContainText('That’s 612 g of filament.');
  const a11y = await new AxeBuilder({ page }).analyze();
  // Each by rule and where, so a failure says which element.
  expect(a11y.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
  await page.getByRole('button', { name: 'Weigh it in' }).click();
  await expect(page.getByRole('status')).toHaveText('PLA Black 2 is 612 g. BAM! has it.');
  const grams = (await (await fakes.get('/filament/black_2')).json()) as { grams: number };
  expect(grams.grams).toBe(612);
  await page.request.delete('/api/session', { data: {} });
});

// A key pair made for this test, never Throne's: tools/web/e2e.sh gives
// the POP with printers its public half, as an admin gives POP Throne's.
const THRONE_TEST_KEY = createPrivateKey(
  '-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIJBnzrGBwkQpT3QjtAeEhmPd/bAxkuSSRtfm76MvajcD\n-----END PRIVATE KEY-----\n',
);

test('what is chipped in on Throne reaches the request, signed as Throne signs it', async ({ page }) => {
  // Signed in as the page is, so the phone below sees the requests.
  const request = page.request;
  // #82 and #83 end to end: asked for, linked on the desk's API, and a
  // contribution delivered to the real binary's webhook.
  const signedIn = await request.post('/api/session', {
    data: { username: 'e2e', password: process.env.POP_E2E_ADMIN_PASSWORD },
  });
  expect(signedIn.status()).toBe(200);
  const asked = await request.post('/api/requests', { data: { material: 'ASA', color: 'Throne test orange' } });
  expect(asked.status(), await asked.text()).toBe(201);
  const { id } = (await asked.json()) as { id: number };
  const linked = await request.put(`/api/admin/requests/${id}/throne`, { data: { item: 'Orange ASA 1 kg', goal_cents: 2400 } });
  expect(linked.status(), await linked.text()).toBe(200);

  const body = JSON.stringify({
    contract_version: '1',
    event_id: `e2e-${id}`,
    event_type: 'contribution_purchased',
    data: { creator_id: 'c1', creator_username: 'space', gifter_username: 'Anonymous', item_name: 'Orange ASA 1 kg', item_thumbnail_url: 'https://example.org/t.png', amount: 600, currency: 'USD' },
  });
  const t = String(Math.floor(Date.now() / 1000));
  const signature = sign(null, Buffer.from(`${t}.${body}`), THRONE_TEST_KEY).toString('hex');
  const deliver = (sig: string) =>
    request.post('/api/throne/webhook', {
      headers: { 'Content-Type': 'application/json; charset=utf-8', 'X-Signature-Timestamp': t, 'X-Signature-Ed25519': sig },
      data: body,
    });
  // Not Throne's signature: nothing happens.
  expect((await deliver('00'.repeat(64))).status()).toBe(401);
  expect((await deliver(signature)).status()).toBe(200);
  // Again: the same delivery, taken once.
  expect(((await (await deliver(signature)).json()) as { already?: boolean }).already).toBe(true);

  await page.goto('/');
  const req = page.getByTestId('request').filter({ hasText: 'Throne test orange ASA' });
  await expect(req.getByTestId('on-wishlist')).toHaveText('$6.00 of $24.00 chipped in');
  await expect(req.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '25');
  await request.delete(`/api/requests/${id}`, { data: {} });
  await request.delete('/api/session', { data: {} });
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test('the filament on the shelf is under the printers', async ({ page }) => {
    await page.goto('/');
    const shelf = page.getByTestId('phone-filament');
    await expect(shelf.getByRole('heading', { name: 'Filament on the shelf' })).toBeVisible();
    await expect(shelf.getByTestId('shelf-color').filter({ hasText: 'Coral' })).toBeVisible();
    // It fits the phone: nothing runs off the side.
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(390);
  });

  test('a member asks for a color, and sees it listed as theirs', async ({ page }) => {
    // #81 end to end, signed in on the phone.
    const signedIn = await page.request.post('/api/session', {
      data: { username: 'e2e', password: process.env.POP_E2E_ADMIN_PASSWORD },
    });
    expect(signedIn.status()).toBe(200);
    await page.goto('/');
    const requests = page.getByTestId('requests');
    await requests.getByRole('button', { name: 'Ask for a color' }).click();
    await requests.getByLabel('Material').selectOption('PETG');
    await requests.getByLabel('Color').fill('Glow green');
    await requests.getByLabel(/Note/).fill('For the night-light');
    await requests.getByRole('button', { name: 'Ask', exact: true }).click();
    const mine = requests.getByTestId('request').filter({ hasText: 'Glow green PETG' });
    await expect(mine).toContainText('For the night-light');
    await expect(mine).toContainText('E2E');
    const a11y = await new AxeBuilder({ page }).analyze();
    // Each by rule and where, so a failure says which element.
    expect(a11y.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    // Theirs alone: withdrawn, it's gone.
    await mine.getByRole('button', { name: 'Withdraw' }).click();
    await expect(mine).toHaveCount(0);
    await page.request.delete('/api/session', { data: {} });
  });
});
