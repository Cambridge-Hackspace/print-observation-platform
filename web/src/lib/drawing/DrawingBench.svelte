<!--
  The live drawing's frame rate (#95), measured: /bench/drawing draws a
  300-layer part as the kiosk's "your print" does, turning, with the
  printer moving through every layer, and counts the frames the browser
  shows. Open it on the kiosk's own screen; tools/drawing-bench runs it in
  a browser and prints what it found.

  It reads nothing of POP's but the part's drawing, a file of the app's.
-->
<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import PrintDrawing from './PrintDrawing.svelte';
  import type { DrawingNow } from '../generated/DrawingNow';

  const params = new URLSearchParams(location.search);
  /** How big it's drawn, in CSS pixels: the kiosk's "your print" is 220. */
  const size = Number(params.get('size') ?? 220);
  /** How long it's measured for, after a few seconds settling. */
  const seconds = Number(params.get('seconds') ?? 15);
  /** 'auto', as the kiosk draws it: 3D where the machine can, 2D where it
   *  can't. 'webgl' measures 3D however slow; '2d', the flat view. */
  const mode = (['2d', 'webgl'] as const).find((m) => m === params.get('mode')) ?? 'auto';
  const LAYERS = 300;

  type BenchResult = {
    mode: string;
    renderer: string;
    /** Why it's 2D, when 'auto' tried 3D first. */
    fellBack: string | null;
    gpu: string | null;
    size: number;
    seconds: number;
    frames: number;
    fps: number;
    /** The slowest frame of each twenty, in milliseconds. */
    p95ms: number;
    worstMs: number;
  };

  let now = $state<DrawingNow>({ layer: 0, layers: LAYERS, fraction: 0, nozzle: null, approximate: false, stopped: false });
  let result = $state<BenchResult | null>(null);
  let status = $state('Loading the part…');
  let frame = 0;

  /** What the browser says it draws with, when it says. */
  function gpu(): string | null {
    const c = document.querySelector('[data-testid="print-drawing"] canvas') as HTMLCanvasElement | null;
    const gl = (c?.getContext('webgl2') ?? c?.getContext('webgl')) as WebGLRenderingContext | null;
    if (!gl) return null;
    const info = gl.getExtension('WEBGL_debug_renderer_info');
    return String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
  }

  onMount(() => {
    const start = performance.now();
    const settle = 3000;
    const times: number[] = [];
    let last = 0;
    const tick = (t: number) => {
      // Through every layer in twenty seconds, along each as it goes.
      const at = (((t - start) / 20000) % 1) * LAYERS;
      now = { ...now, layer: Math.floor(at), fraction: at % 1 };
      const fig = document.querySelector('[data-testid="print-drawing"]') as HTMLElement | null;
      const drawing = fig && fig.dataset.renderer !== 'none';
      if (!drawing) {
        status = 'Loading the part…';
      } else if (t - start > settle) {
        if (last) times.push(t - last);
        last = t;
        status = `Measuring: ${Math.ceil(seconds - times.reduce((a, b) => a + b, 0) / 1000)} s left`;
        if (times.reduce((a, b) => a + b, 0) >= seconds * 1000) {
          const total = times.reduce((a, b) => a + b, 0) / 1000;
          const sorted = [...times].sort((a, b) => a - b);
          result = {
            mode,
            renderer: fig!.dataset.renderer!,
            fellBack: fig!.dataset.fellBack || null,
            gpu: gpu(),
            size,
            seconds: Math.round(total * 10) / 10,
            frames: times.length,
            fps: Math.round((times.length / total) * 10) / 10,
            p95ms: Math.round(sorted[Math.floor(sorted.length * 0.95)]! * 10) / 10,
            worstMs: Math.round(sorted.at(-1)! * 10) / 10,
          };
          (window as unknown as { popBench?: BenchResult }).popBench = result;
          status = 'Done';
          return;
        }
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
  });
  onDestroy(() => cancelAnimationFrame(frame));
</script>

<main class="bench" data-testid="bench">
  <h1>Drawing frame rate</h1>
  <p class="muted">A 300-layer part, drawn at {size} px as the kiosk draws a print, turning, with the printer moving through every layer.</p>
  <PrintDrawing printer="bench" {now} {size} {mode} turning src="/bench/cylinder-300.drawing" />
  <p data-testid="bench-status">{status}</p>
  {#if result}
    <dl data-testid="bench-result">
      <dt>Frames a second</dt>
      <dd data-testid="bench-fps">{result.fps}</dd>
      <dt>Slowest of each twenty frames</dt>
      <dd>{result.p95ms} ms</dd>
      <dt>Slowest frame</dt>
      <dd>{result.worstMs} ms</dd>
      <dt>Drawn with</dt>
      <dd>{result.renderer}{result.gpu ? `: ${result.gpu}` : ''}</dd>
      {#if result.fellBack}
        <dt>Drawn in 2D because</dt>
        <dd>{result.fellBack === 'software' ? 'the browser draws WebGL in software: no GPU' : '3D turned too slowly'}</dd>
      {/if}
      <dt>Measured over</dt>
      <dd>{result.frames} frames, {result.seconds} s</dd>
    </dl>
  {/if}
</main>

<style>
  .bench {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 24px;
    color: var(--pop-text);
    background: var(--pop-ground);
    min-height: 100vh;
  }
  h1 {
    margin: 0;
    font-size: 24px;
  }
  p {
    margin: 0;
  }
  dl {
    display: grid;
    grid-template-columns: max-content auto;
    gap: 4px 16px;
    margin: 0;
  }
  dd {
    margin: 0;
    font-variant-numeric: tabular-nums;
  }
</style>
