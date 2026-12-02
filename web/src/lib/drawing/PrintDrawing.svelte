<!--
  The print as it builds (#95): its printed layers in sage, the one being
  printed drawn up to the nozzle, and a faint dashed ghost of what is to
  come. WebGL (three.js) where the browser has it, the geometry uploaded
  once and only how far along it changing; otherwise a 2D canvas, from
  above. It is a drawing of what the file says, not a camera.

  Until the drawing arrives, or for a print POP has none of, it shows
  `fallback`.
-->
<script lang="ts">
  import { onDestroy, onMount, type Snippet } from 'svelte';
  import type { DrawingNow } from '../generated/DrawingNow';
  import { decode } from './decode';
  import { described, reached, scene, type Scene } from './scene';
  import { isSoftware, rendererOf, tooSlow, SAMPLE } from './renderer';

  let {
    printer,
    now,
    size = 220,
    mode = 'auto',
    turning = false,
    fallback,
    src,
  }: {
    /** Its BAM! id. */
    printer: string;
    now: DrawingNow;
    /** Its width and height, in CSS pixels. */
    size?: number;
    /** 'auto' turns it in WebGL where the machine can, and draws it in 2D
     *  where it can't (software rendering, or too slow); '2d' never tries
     *  (the tower's many small cards); 'webgl' never gives up (the bench). */
    mode?: 'auto' | '2d' | 'webgl';
    /** Slowly turning, as the kiosk does when no one is touching it. */
    turning?: boolean;
    fallback?: Snippet;
    /** Where the drawing comes from: the printer's print, unless the bench
     *  (/bench/drawing) gives its own. */
    src?: string;
  } = $props();

  // Round 6's colors, as numbers for the renderers (design/tokens.css).
  const SAGE = '#c3d7bb';
  const LAYER = '#a3bd99';
  const INK = '#121a14';
  const CORAL = '#f7b294';

  let canvas = $state<HTMLCanvasElement | null>(null);
  let sc = $state<Scene | null>(null);
  let renderer = $state<'webgl' | '2d' | null>(null);
  /** Why it's 2D, when it was asked for 'auto' and tried WebGL first. */
  let fellBack = $state<'software' | 'slow' | null>(null);
  let gl: Gl | null = null;
  let starting = false;
  let loadedFor = '';
  let alive = true;

  const reduced = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

  // One fetch a print: the same printer on another print has another
  // number of layers, or another drawing URL's ETag.
  $effect(() => {
    const key = `${printer}/${now.layers}`;
    if (key === loadedFor) return;
    loadedFor = key;
    void load(key);
  });

  async function load(key: string) {
    try {
      const res = await fetch(src ?? `/api/printers/${encodeURIComponent(printer)}/drawing`);
      // A refusal is no drawing, and decodes as none.
      const d = decode(new Uint8Array(await res.arrayBuffer()));
      if (!d || !alive || key !== loadedFor) return;
      sc = scene(d);
    } catch {
      // No drawing: the fallback stays.
    }
  }

  $effect(() => {
    if (!sc || !canvas) return;
    if (!starting) {
      starting = true;
      void start(sc, canvas);
    }
    draw();
  });

  async function start(s: Scene, c: HTMLCanvasElement) {
    if (mode !== '2d' && typeof WebGLRenderingContext !== 'undefined') {
      try {
        gl = await webgl(s, c);
        renderer = 'webgl';
        draw();
        return;
      } catch (e) {
        gl = null;
        if (e === SOFTWARE) fellBack = 'software';
      }
    }
    renderer = '2d';
    draw();
  }

  /** Give up turning: 2D from now on, on a fresh canvas (one that has had
   *  WebGL can't be drawn on in 2D). */
  function toFlat(why: 'software' | 'slow') {
    gl?.dispose();
    gl = null;
    fellBack = why;
    renderer = '2d';
  }

  function draw() {
    if (!sc || !canvas) return;
    if (gl) gl.draw(now);
    else if (renderer === '2d') flat(sc, canvas, now);
  }

  onMount(() => () => {
    alive = false;
  });
  onDestroy(() => gl?.dispose());

  /** From above: the layer below in its layer color, this one up to the
   *  nozzle, the top layer's outline as a dashed ghost. */
  function flat(s: Scene, c: HTMLCanvasElement, at: DrawingNow) {
    if (typeof CanvasRenderingContext2D === 'undefined') return;
    const ctx = c.getContext('2d');
    if (!ctx) return;
    const ratio = globalThis.devicePixelRatio ?? 1;
    c.width = size * ratio;
    c.height = size * ratio;
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, size, size);
    const b = s.drawing.bounds;
    const span = Math.max(b.maxX - b.minX, b.maxY - b.minY, 1);
    const k = (size * 0.85) / span;
    const ox = (size - (b.maxX - b.minX) * k) / 2;
    const oy = (size - (b.maxY - b.minY) * k) / 2;
    // The bed's y grows away from the front: drawn up the screen.
    const px = (x: number) => ox + (x - b.minX) * k;
    const py = (y: number) => size - (oy + (y - b.minY) * k);
    const { layer, upto } = reached(s, at);
    const stroke = (paths: Float32Array[], color: string, width: number, limit = Infinity) => {
      ctx.strokeStyle = color;
      ctx.lineWidth = width;
      ctx.beginPath();
      let done = 0;
      for (const p of paths) {
        ctx.moveTo(px(p[0]!), py(p[1]!));
        for (let i = 2; i < p.length; i += 2) {
          const seg = Math.hypot(p[i]! - p[i - 2]!, p[i + 1]! - p[i - 1]!);
          if (done + seg > limit) {
            const t = seg > 0 ? (limit - done) / seg : 0;
            ctx.lineTo(px(p[i - 2]! + t * (p[i]! - p[i - 2]!)), py(p[i - 1]! + t * (p[i + 1]! - p[i - 1]!)));
            ctx.stroke();
            return;
          }
          done += seg;
          ctx.lineTo(px(p[i]!), py(p[i + 1]!));
        }
      }
      ctx.stroke();
    };
    ctx.globalAlpha = at.stopped ? 0.45 : 1;
    ctx.setLineDash([4, 4]);
    ctx.globalAlpha *= 0.35;
    stroke(s.drawing.layers[s.drawing.layers.length - 1]!.paths, INK, 1);
    ctx.setLineDash([]);
    ctx.globalAlpha = at.stopped ? 0.45 : 1;
    if (layer > 0) stroke(s.drawing.layers[layer - 1]!.paths, LAYER, 2);
    stroke(s.drawing.layers[layer]!.paths, SAGE, 2.5, upto);
    if (at.nozzle) {
      ctx.fillStyle = CORAL;
      ctx.strokeStyle = INK;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(px(at.nozzle[0]), py(at.nozzle[1]), 4, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    }
  }

  type Gl = { draw(at: DrawingNow): void; dispose(): void };

  /** Thrown when the browser's WebGL is software, in 'auto'. */
  const SOFTWARE = new Error('software rendering');

  /** A fixed three-quarter view, turning slowly when asked and motion is
   *  welcome; the geometry is uploaded once, and only how far along it is
   *  changes. */
  async function webgl(s: Scene, c: HTMLCanvasElement): Promise<Gl> {
    const THREE = await import('three');
    const r = new THREE.WebGLRenderer({ canvas: c, antialias: true, alpha: true });
    if (mode === 'auto' && isSoftware(rendererOf(r.getContext()))) {
      r.dispose();
      throw SOFTWARE;
    }
    r.setPixelRatio(globalThis.devicePixelRatio ?? 1);
    r.setSize(size, size, false);
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', new THREE.BufferAttribute(s.positions, 3));
    geometry.setAttribute('layer', new THREE.BufferAttribute(s.layer, 1));
    geometry.setAttribute('along', new THREE.BufferAttribute(s.along, 1));
    const uniforms = {
      uLayer: { value: 0 },
      uUpto: { value: 0 },
      uDim: { value: 1 },
      uSage: { value: new THREE.Color(SAGE) },
      uLayerColor: { value: new THREE.Color(LAYER) },
      uInk: { value: new THREE.Color(INK) },
    };
    const material = new THREE.ShaderMaterial({
      uniforms,
      transparent: true,
      depthWrite: false,
      vertexShader: `
        attribute float layer;
        attribute float along;
        varying float vLayer;
        varying float vAlong;
        void main() {
          vLayer = layer;
          vAlong = along;
          gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
        }`,
      fragmentShader: `
        uniform float uLayer;
        uniform float uUpto;
        uniform float uDim;
        uniform vec3 uSage;
        uniform vec3 uLayerColor;
        uniform vec3 uInk;
        varying float vLayer;
        varying float vAlong;
        void main() {
          if (vLayer < uLayer - 0.5) {
            // Printed: sage, every other layer a shade deeper, for its layer lines.
            vec3 c = mod(floor(vLayer + 0.5), 2.0) < 1.0 ? uSage : uLayerColor;
            gl_FragColor = vec4(c * uDim, 1.0);
          } else if (vLayer < uLayer + 0.5 && vAlong <= uUpto) {
            gl_FragColor = vec4(uSage * uDim, 1.0);
          } else {
            // To come: a faint dashed ghost.
            if (mod(vAlong, 2.0) > 1.0) discard;
            gl_FragColor = vec4(uInk, 0.25 * uDim);
          }
        }`,
    });
    const lines = new THREE.LineSegments(geometry, material);
    const b = s.drawing.bounds;
    const cx = (b.minX + b.maxX) / 2;
    const cy = (b.minY + b.maxY) / 2;
    // The bed is x, y with z up; three's up is y.
    const part = new THREE.Group();
    part.rotation.x = -Math.PI / 2;
    lines.position.set(-cx, -cy, 0);
    part.add(lines);
    const nozzle = new THREE.Mesh(
      new THREE.SphereGeometry(Math.max(b.maxX - b.minX, b.maxY - b.minY, 1) / 40, 12, 8),
      new THREE.MeshBasicMaterial({ color: CORAL }),
    );
    nozzle.visible = false;
    part.add(nozzle);
    const world = new THREE.Scene();
    world.add(part);
    const span = Math.max(b.maxX - b.minX, b.maxY - b.minY, b.maxZ, 1);
    const camera = new THREE.PerspectiveCamera(30, 1, span / 100, span * 20);
    const distance = span * 2.6;
    let angle = Math.PI / 4;
    const place = () => {
      camera.position.set(Math.cos(angle) * distance, distance * 0.7, Math.sin(angle) * distance);
      camera.lookAt(0, b.maxZ / 3, 0);
    };
    place();
    let frame = 0;
    let last = 0;
    // The first frames of turning, timed: too slow, and it's drawn in 2D.
    const timed: number[] = [];
    const spin = (t: number) => {
      if (last) timed.length < SAMPLE && timed.push(t - last);
      angle += ((t - (last || t)) / 1000) * 0.15;
      last = t;
      place();
      r.render(world, camera);
      if (mode === 'auto' && timed.length === SAMPLE && tooSlow(timed)) {
        frame = 0;
        toFlat('slow');
        return;
      }
      frame = requestAnimationFrame(spin);
    };
    if (turning && !reduced) frame = requestAnimationFrame(spin);
    return {
      draw(at) {
        const { layer, upto } = reached(s, at);
        uniforms.uLayer.value = layer;
        uniforms.uUpto.value = upto;
        uniforms.uDim.value = at.stopped ? 0.5 : 1;
        if (at.nozzle) {
          nozzle.visible = true;
          nozzle.position.set(at.nozzle[0] - cx, at.nozzle[1] - cy, s.drawing.layers[layer]!.z);
        } else nozzle.visible = false;
        if (!frame) r.render(world, camera);
      },
      dispose() {
        cancelAnimationFrame(frame);
        geometry.dispose();
        material.dispose();
        r.dispose();
      },
    };
  }
</script>

<figure
  class="drawing"
  data-testid="print-drawing"
  data-layer={now.layer}
  data-fraction={now.fraction.toFixed(2)}
  data-stopped={now.stopped}
  data-approximate={now.approximate}
  data-renderer={renderer ?? 'none'}
  data-fell-back={fellBack ?? ''}
  class:stopped={now.stopped}
  style:width="{size}px"
>
  {#if sc}
    {#key fellBack}
      <canvas bind:this={canvas} width={size} height={size} style:width="{size}px" style:height="{size}px" aria-hidden="true"></canvas>
    {/key}
  {:else}
    {@render fallback?.()}
  {/if}
  {#if now.approximate && !now.stopped}
    <span class="about" aria-hidden="true">About here</span>
  {/if}
  <figcaption class="visually-hidden">{described(now)}</figcaption>
</figure>

<style>
  .drawing {
    position: relative;
    margin: 0;
    flex: none;
  }
  .drawing.stopped canvas {
    filter: saturate(0.4);
  }
  .about {
    position: absolute;
    bottom: 4px;
    left: 4px;
    font-size: 13px;
    color: var(--pop-muted);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>
