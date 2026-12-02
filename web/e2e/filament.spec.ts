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

  const a11y = await new AxeBuilder({ page }).analyze();
  expect(a11y.violations.map((v) => v.id)).toEqual([]);

  // A print uses some, in BAM!: the shelf says so without a reload.
  await weigh('coral', 512);
  await expect(coral).toContainText('512 g');

  await page.getByRole('button', { name: 'Back to the printers' }).click();
  await expect(page.getByTestId('tower')).toBeVisible();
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
});
