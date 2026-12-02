import { defineConfig } from '@playwright/test';

// The live drawing's frame rate (#95), measured in a browser against a
// running POP: `npx playwright test -c playwright.bench.config.ts`, with
// POP_URL set. A measurement, not a test: it reports, and fails only if
// nothing was drawn. tools/drawing-bench/README.md says how to run it on
// the kiosk itself.
export default defineConfig({
  testDir: 'bench',
  workers: 1,
  timeout: 180_000,
  reporter: [['list']],
  use: {
    baseURL: process.env.POP_URL ?? 'http://127.0.0.1:8080',
    viewport: { width: 1280, height: 800 },
    // The GPU, where the machine has one; Chromium's own software
    // rendering otherwise, which the result names.
    launchOptions: { args: ['--enable-gpu', '--ignore-gpu-blocklist', '--use-angle=default'] },
  },
});
