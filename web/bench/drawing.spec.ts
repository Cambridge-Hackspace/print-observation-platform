import { expect, test } from '@playwright/test';

// The live drawing's frame rate (#95): /bench/drawing, at the sizes the
// screens draw it. Prints each result; see playwright.bench.config.ts.

type Result = { mode: string; renderer: string; fellBack: string | null; gpu: string | null; size: number; seconds: number; frames: number; fps: number; p95ms: number; worstMs: number };

for (const [name, query, renderer] of [
  // As the kiosk draws it: 3D where it can, 2D where it can't.
  ['your print, as the kiosk draws it, 220 px', 'size=220', null],
  ['your print, 3D however slow, 220 px', 'size=220&mode=webgl', 'webgl'],
  ['a large screen, 3D however slow, 600 px', 'size=600&mode=webgl', 'webgl'],
  ['a tower card, 2D, 84 px', 'size=84&mode=2d', '2d'],
] as const) {
  test(name, async ({ page }) => {
    await page.goto(`/bench/drawing?seconds=15&${query}`);
    await expect(page.getByTestId('bench-status')).toHaveText('Done', { timeout: 120_000 });
    const r = (await page.evaluate(() => (window as unknown as { popBench: unknown }).popBench)) as Result;
    console.log(`BENCH ${name}: ${JSON.stringify(r)}`);
    expect(r.frames, 'something was drawn').toBeGreaterThan(0);
    if (renderer) expect(r.renderer).toBe(renderer);
    // Left to choose, it is 3D only where 3D keeps up.
    else if (r.renderer === 'webgl') expect(r.fps).toBeGreaterThanOrEqual(30);
    else expect(r.fellBack).toBeTruthy();
  });
}
