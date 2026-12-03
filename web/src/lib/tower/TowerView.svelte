<script lang="ts">
  // The tower's home screen (#49), as given: Tower.svelte connects it to the
  // live stream. One card per printer, most needed first.
  import { sensitive } from '../feedback/sensitive';
  import { onDestroy, onMount } from 'svelte';
  import { prefersReducedMotion } from 'svelte/motion';
  import type { Connection } from '../live';
  import type { ScreenState } from '../screen';
  import { Icon, Logo, Pine, Fern, Shroom, PrinterDrawing, ProgressBar, StatusSquare, Version } from '../design';
  import PrintDrawing from '../drawing/PrintDrawing.svelte';
  import { byNeed, card, clock, countLabels, need, type Need, lineWords } from './need';
  import { AutoScroll, DEFAULTS } from './autoscroll';
  import Qr from './Qr.svelte';
  import { followUrl } from '../phone/tabs';
  import type { TowerPrinter } from '../generated/TowerPrinter';

  let {
    screen,
    connection,
    now,
    onopen = () => {},
    onbed = () => {},
    oncamera = () => {},
    onfilament = () => {},
  }: {
    screen: ScreenState;
    connection: Connection;
    /** The time shown, and that "done about" counts from. */
    now: Date;
    /** A printer that needs a hand was tapped, by id (#55). */
    onopen?: (id: string) => void;
    /** A printer with a print on its bed was tapped, by id (#47). */
    onbed?: (id: string) => void;
    /** Watch a printer's camera, full screen (#58). */
    oncamera?: (id: string) => void;
    /** Open the filament on the shelf (#77). */
    onfilament?: () => void;
  } = $props();

  const printers = $derived(byNeed(screen.printers));
  const tally = $derived(countLabels(screen.printers));
  const phone = $derived(screen.status?.public_url ?? null);

  const COLOR: Record<Need, string> = {
    needs_hand: 'var(--pop-coral)',
    printing: 'var(--pop-sage)',
    done: 'var(--pop-butter)',
    free: 'var(--pop-text)',
    offline: 'var(--pop-dim)',
  };
  // Each printer drawn in its own colors, kept as it moves up and down.
  const BODIES = [
    ['var(--pop-sage)', 'var(--pop-coral)'],
    ['var(--pop-coral)', 'var(--pop-butter)'],
    ['var(--pop-butter)', 'var(--pop-coral)'],
    ['var(--pop-butter)', 'var(--pop-sage)'],
  ] as const;
  const colors = (p: TowerPrinter) => {
    if (need(p) === 'offline') return ['#6f7d72', 'var(--pop-dim)'] as const;
    let h = 0;
    for (const c of p.id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
    return BODIES[h % BODIES.length]!;
  };

  let list: HTMLDivElement | undefined = $state();
  let frame = 0;
  onMount(() => {
    if (!list) return;
    const scroller = new AutoScroll(list, performance.now(), {
      ...DEFAULTS,
      reducedMotion: prefersReducedMotion.current,
    });
    const touched = () => scroller.touch(performance.now());
    for (const e of ['pointerdown', 'wheel', 'keydown', 'touchstart'] as const) {
      window.addEventListener(e, touched, { passive: true });
    }
    let last = performance.now();
    const step = (t: number) => {
      scroller.tick(t, t - last);
      last = t;
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => {
      for (const e of ['pointerdown', 'wheel', 'keydown', 'touchstart'] as const) {
        window.removeEventListener(e, touched);
      }
    };
  });
  onDestroy(() => cancelAnimationFrame(frame));
</script>

<div class="tower" data-testid="tower" data-connection={connection}>
  <header>
    <div class="brand">
      <Logo />
      <span class="name">POP</span>
      <span class="muted">Print tower</span>
    </div>
    <ul class="tally" aria-label="Printers by state">
      {#each tally as t (t.need)}
        <li class="tag"><StatusSquare color={COLOR[t.need]} label={t.text} /></li>
      {/each}
    </ul>
    <div class="right">
      {#if screen.filament !== null}
        <button type="button" class="shelf" onclick={onfilament}><Icon name="spool" size={22} />Filament</button>
      {/if}
      <span class="clock muted" data-testid="clock">{clock(now)}</span>
    </div>
  </header>

  {#if connection !== 'live'}
    <p class="stale" role="status" data-testid="connection">
      {connection === 'connecting' ? 'Connecting' : 'Reconnecting: what you see may be out of date'}
    </p>
  {/if}

  <div class="list" bind:this={list} data-testid="printers">
    {#each printers as p (p.id)}
      {@const n = need(p)}
      {@const w = card(p, now)}
      {@const [body, nozzle] = colors(p)}
      <article class="card" class:hi={n === 'needs_hand'} data-testid="printer" data-need={n}>
        {#if n === 'needs_hand'}
          <!-- The whole card opens what it needs (#55). -->
          <button type="button" class="open" aria-label="See what {p.name} needs" onclick={() => onopen(p.id)}></button>
        {:else if n === 'done'}
          <!-- And one done says what is on its bed, to clear it (#47). -->
          <button type="button" class="open" aria-label="Clear {p.name}'s bed" onclick={() => onbed(p.id)}></button>
        {/if}
        <div class="tile">
          {#snippet still()}
            <PrinterDrawing
              kind="open"
              {body}
              {nozzle}
              size={84}
              part={n === 'needs_hand' || n === 'printing' || n === 'done'}
              label="{p.name}, {w.state}"
            />
          {/snippet}
          {#if p.drawing}
            <!-- Its print as it builds (#95): from above, in 2D, as a card
                 among many is too small and too many for each its own WebGL. -->
            <PrintDrawing printer={p.id} now={p.drawing} size={84} mode="2d" fallback={still} />
          {:else}
            {@render still()}
          {/if}
        </div>
        <div class="who">
          <h2>{p.name}</h2>
          <span style:color={COLOR[n]}><StatusSquare color={COLOR[n]} label={w.state} /></span>
        </div>
        <div class="what">
          <span class="job" use:sensitive={'file'}>{w.job}</span>
          {#if n === 'free' || n === 'offline' || p.state.progress === null}
            <div class="empty" aria-hidden="true"></div>
          {:else}
            <ProgressBar
              value={n === 'done' ? 1 : p.state.progress}
              label="{p.name}: {w.left}"
              height={24}
              color={n === 'needs_hand' ? 'var(--pop-coral)' : n === 'done' ? 'var(--pop-butter)' : 'var(--pop-sage)'}
              layer={n === 'needs_hand' ? '#e3957a' : n === 'done' ? 'var(--pop-butter)' : 'var(--pop-sage-layer)'}
            />
          {/if}
          <div class="under"><span>{w.left}</span><span class="muted">{w.right}</span></div>
          {#if lineWords(p)}<div class="line" data-testid="line" use:sensitive={'name'}>{lineWords(p)}</div>{/if}
        </div>
        {#if p.camera}
          <button type="button" class="cam" aria-label="Watch {p.name}'s camera" onclick={() => oncamera(p.id)}>
            <Icon name="camera" size={36} />
          </button>
        {/if}
        {#if phone && n === 'printing'}
          <!-- Follow this print from a phone, on its own page (#65). -->
          <div class="follow">
            <Qr text={followUrl(phone, p.id)} size={56} label="Follow {p.name} on your phone" />
          </div>
        {/if}
      </article>
    {:else}
      <p class="none muted">No printers yet: an admin adds them from BAM!.</p>
    {/each}
  </div>

  <footer>
    <Icon name="down" size={40} color="var(--pop-butter)" weight={2.6} />
    <div class="prompt">
      <span class="tap">Tap your card to start printing</span>
      <span class="muted">The card reader is just below this screen</span>
    </div>
    {#if phone}
      <div class="phone">
        <Qr text={phone} size={64} label="A QR code for {phone}" />
        <span>Follow a print from your phone</span>
      </div>
    {/if}
    <svg class="scene" width="230" height="96" viewBox="0 0 230 96" aria-hidden="true">
      <Pine x={40} b={84} h={70} fill="var(--pop-far)" />
      <Pine x={200} b={84} h={84} fill="var(--pop-far)" />
      <Pine x={160} b={84} h={56} fill="var(--pop-mid)" />
      <rect x="-4" y="84" width="238" height="14" fill="var(--pop-moss)" stroke="var(--pop-ink)" stroke-width="3" />
      <Fern x={90} b={84} h={40} color="var(--pop-sage)" />
      <Shroom x={124} b={84} s={15} cap="var(--pop-coral)" />
      <Shroom x={148} b={84} s={9} cap="var(--pop-butter)" />
    </svg>
    <div class="version"><Version compact /></div>
  </footer>
</div>

<style>
  .tower {
    box-sizing: border-box;
    height: 100vh;
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 28px 56px 32px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .right {
    display: flex;
    align-items: center;
    gap: 20px;
  }
  .shelf {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 8px 14px;
    font: inherit;
    font-size: 17px;
    color: var(--pop-text);
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: 3px 3px 0 var(--pop-ink);
    cursor: pointer;
  }
  .shelf:focus-visible {
    outline: 3px solid var(--pop-butter);
    outline-offset: 2px;
  }
  .name {
    font-size: 24px;
    font-weight: 600;
  }
  .brand .muted {
    font-size: 18px;
  }
  .muted {
    color: var(--pop-muted);
  }
  .tally {
    display: flex;
    gap: 10px;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .tag {
    font-size: 16px;
    padding: 7px 12px;
    border: 2px solid var(--pop-line);
    border-radius: 4px;
  }
  .clock {
    font-size: 22px;
    font-variant-numeric: tabular-nums;
  }
  .stale {
    margin: 0;
    padding: 8px 14px;
    background: var(--pop-butter);
    color: var(--pop-ink);
    border-radius: 4px;
    font-size: 17px;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: none;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .card {
    display: flex;
    align-items: center;
    gap: 24px;
    padding: 12px 24px 12px 12px;
    flex: none;
    background: var(--pop-panel);
    border: 3px solid var(--pop-ink);
    border-radius: var(--pop-radius);
  }
  .card.hi {
    box-shadow: var(--pop-shadow);
  }
  .cam {
    /* Above the card's own "needs a hand" button, so both can be tapped. */
    position: relative;
    z-index: 1;
    flex: none;
    width: 64px;
    height: 64px;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--pop-cream);
    border: 3px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .follow {
    flex: none;
    margin-left: auto;
    line-height: 0;
  }
  .card {
    position: relative;
  }
  .open {
    position: absolute;
    inset: 0;
    width: 100%;
    background: transparent;
    border: 0;
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .open:focus-visible {
    outline: 3px solid var(--pop-cream);
    outline-offset: 3px;
  }
  .tile {
    width: 104px;
    height: 84px;
    flex: none;
    display: flex;
    justify-content: center;
    background: var(--pop-panel-2);
    border-radius: 4px;
  }
  .who {
    width: 230px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 17px;
  }
  h2 {
    margin: 0;
    font-size: 24px;
    font-weight: 600;
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 9px;
    font-size: 17px;
  }
  .job {
    min-height: 1.3em;
  }
  .empty {
    height: 24px;
    box-sizing: border-box;
    border: 2px dashed var(--pop-line);
    border-radius: 3px;
  }
  .under {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  .none {
    font-size: 20px;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 22px;
    padding-left: 26px;
    height: 104px;
    flex: none;
    overflow: hidden;
    background: var(--pop-panel);
    border: 3px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: var(--pop-shadow);
    position: relative;
  }
  /* In the corner below the arrow, clear of the prompt, the phone's QR code
     and the scene: the footer's layout is unchanged. */
  .version {
    position: absolute;
    left: 10px;
    bottom: 4px;
  }
  .prompt {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
    font-size: 17px;
  }
  .tap {
    font-size: 30px;
    font-weight: 600;
  }
  .phone {
    display: flex;
    align-items: center;
    gap: 14px;
    padding-right: 8px;
  }
  .phone span {
    font-size: 15px;
    line-height: 1.35;
    width: 130px;
  }
  .scene {
    flex: none;
    align-self: flex-end;
  }
  .line {
    font-size: 15px;
    color: var(--pop-butter);
  }
</style>
