// When the print's drawing (#95) turns in 3D, and when it's 2D.
import { describe, expect, it } from 'vitest';
import { FRAME_BUDGET_MS, SAMPLE, isSoftware, tooSlow } from './renderer';

describe('software rendering', () => {
  it('is known by the names browsers give it', () => {
    for (const s of [
      // The reaper guest's Chromium, measured at 7 fps (tools/drawing-bench).
      'ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)',
      'llvmpipe (LLVM 19.1.7, 256 bits)',
      'ANGLE (Mesa, llvmpipe (LLVM 15.0.7, 256 bits), OpenGL 4.5)',
      'softpipe',
      'Google SwiftShader',
      'Microsoft Basic Render Driver',
    ]) {
      expect(isSoftware(s), s).toBe(true);
    }
  });

  it('is not a GPU, nor a browser that says nothing', () => {
    for (const s of [
      'ANGLE (Intel, Mesa Intel(R) UHD Graphics 620 (KBL GT2), OpenGL 4.6)',
      'V3D 4.2',
      'ANGLE (AMD, AMD Radeon Graphics (radeonsi, renoir, LLVM 15.0.7), OpenGL 4.6)',
      'Apple M1',
      'Mali-G52',
    ]) {
      expect(isSoftware(s), s).toBe(false);
    }
    expect(isSoftware(null)).toBe(false);
  });
});

describe('turning too slowly', () => {
  const frames = (ms: number, n = SAMPLE) => Array.from({ length: n }, () => ms);

  it('is a typical frame over a thirtieth of a second', () => {
    expect(tooSlow(frames(16.7))).toBe(false);
    expect(tooSlow(frames(FRAME_BUDGET_MS))).toBe(false);
    expect(tooSlow(frames(FRAME_BUDGET_MS + 0.1))).toBe(true);
    // The guest's software WebGL: 140 ms a frame.
    expect(tooSlow(frames(140))).toBe(true);
  });

  it('is the typical frame, not the odd slow one', () => {
    const mostlyFast = [...frames(16.7, SAMPLE - 5), ...frames(500, 5)];
    expect(tooSlow(mostlyFast)).toBe(false);
    const mostlySlow = [...frames(16.7, 10), ...frames(60, SAMPLE - 10)];
    expect(tooSlow(mostlySlow)).toBe(true);
  });

  it('is not decided on too few frames', () => {
    expect(tooSlow(frames(500, SAMPLE - 1))).toBe(false);
  });
});
