// Whether the print's drawing (#95) can turn in 3D here, or is drawn in 2D:
// measured on the machine, not assumed. A browser with no GPU it uses draws
// WebGL in software, too slowly to turn a 300-layer part (7 fps against 2D's
// 60, tools/drawing-bench), so it gets 2D; so does one whose GPU can't keep
// up.

/** Renderers that are software: no GPU. */
const SOFTWARE = /swiftshader|llvmpipe|softpipe|software rasteri[sz]er|microsoft basic render/i;

/** Whether `renderer`, as the browser names it, draws in software. */
export function isSoftware(renderer: string | null): boolean {
  return renderer !== null && SOFTWARE.test(renderer);
}

/** How many frames of turning are timed before deciding. */
export const SAMPLE = 45;

/** The longest a frame may take, typically, and the drawing keep turning
 *  in 3D: 30 frames a second. */
export const FRAME_BUDGET_MS = 1000 / 30;

/** Whether frames that took `ms` each are, typically, too slow: their
 *  median over the budget. Too few to tell is not too slow. */
export function tooSlow(ms: readonly number[]): boolean {
  if (ms.length < SAMPLE) return false;
  const sorted = [...ms].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)]! > FRAME_BUDGET_MS;
}

/** What the browser says draws `gl`, when it says. */
export function rendererOf(gl: WebGLRenderingContext | WebGL2RenderingContext): string | null {
  const info = gl.getExtension('WEBGL_debug_renderer_info');
  const name = gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
  return typeof name === 'string' ? name : null;
}
