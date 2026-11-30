import { expect, test } from '@playwright/test';

// The live drawing's frame rate (#95): /bench/drawing, at the sizes the
// screens draw it. Prints each result; see playwright.bench.config.ts.

type Result = { renderer: string; gpu: string | null; size: number; seconds: number; frames: number; fps: number; p95ms: number; worstMs: number };

for (const [name, query] of [
  ['your print, WebGL, 220 px', 'size=220'],
  ['a large screen, WebGL, 600 px', 'size=600'],
  ['a tower card, 2D, 84 px', 'size=84&mode=2d'],
] as const) {
  test(name, async ({ page }) => {
    await page.goto(`/bench/drawing?seconds=15&${query}`);
    await expect(page.getByTestId('bench-status')).toHaveText('Done', { timeout: 120_000 });
    const r = (await page.evaluate(() => (window as unknown as { popBench: unknown }).popBench)) as Result;
    console.log(`BENCH ${name}: ${JSON.stringify(r)}`);
    expect(r.frames, 'something was drawn').toBeGreaterThan(0);
    expect(r.renderer).toBe(query.includes('2d') ? '2d' : 'webgl');
  });
}
