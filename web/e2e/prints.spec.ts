import AxeBuilder from '@axe-core/playwright';
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

// Sending a print from the browser (#41), in a real browser against the real
// binary: the page sends the file as it is, the server's guard (only
// application/octet-stream, named in X-Filename) takes what the page sends,
// and what POP read from it is shown. The server's tests send requests they
// build themselves, and the page's tests a stand-in POP; this is the one test
// in which the two meet.

const GCODE = '../crates/pop-gcode/tests/fixtures/prusaslicer-mk4s.gcode';

test('a member sends a sliced file from the browser and sees it waiting', async ({ page }) => {
  const signedIn = await page.request.post('/api/session', {
    data: { username: 'e2e', password: process.env.POP_E2E_ADMIN_PASSWORD },
  });
  expect(signedIn.status()).toBe(200);
  await page.goto('/#prints');
  await expect(page.getByRole('heading', { name: 'Your prints' })).toBeVisible();
  await expect(page.getByText(/Nothing is waiting/)).toBeVisible();

  await page.getByLabel('The sliced file').setInputFiles({
    name: 'Bracket – left.gcode',
    mimeType: 'text/x-gcode',
    buffer: readFileSync(GCODE),
  });
  await page.getByRole('button', { name: 'Send to the tower' }).click();
  const sent = page.getByTestId('sent');
  await expect(sent).toContainText('Bracket – left.gcode is waiting for you');
  await expect(sent).toContainText('for MK4S');
  await expect(sent).toContainText('sliced in PrusaSlicer 2.9.4');
  await expect(page.getByTestId('print')).toHaveCount(1);

  // POP kept it as the member's, named as the file was.
  const mine = await (await page.request.get('/api/prints')).json();
  expect(mine.map((p: { filename: string }) => p.filename)).toEqual(['Bracket – left.gcode']);

  const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
  expect(results.violations, JSON.stringify(results.violations, null, 1)).toEqual([]);

  // Deleted, it is gone, here and from POP.
  await page.getByRole('button', { name: 'Delete Bracket – left.gcode' }).click();
  await page.getByRole('button', { name: 'Delete it' }).click();
  await expect(page.getByTestId('print')).toHaveCount(0);
  expect(await (await page.request.get('/api/prints')).json()).toEqual([]);
  await page.request.delete('/api/session', { data: {} });
});
