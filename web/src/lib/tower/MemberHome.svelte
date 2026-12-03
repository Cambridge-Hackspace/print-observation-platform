<script lang="ts">
  // A member's home at the kiosk (#50, #51; round 6 "your print"): once they
  // tap in, their prints running now, each with its progress, its camera and
  // "Something's wrong"; and what else to do. The bar above (KioskSession)
  // says who, counts down, and tags out.
  import { sensitive } from '../feedback/sensitive';
  import { call } from '../api';
  import { Button, PrinterDrawing, ProgressBar } from '../design';
  import PrintDrawing from '../drawing/PrintDrawing.svelte';
  import type { ReportTaken } from '../generated/ReportTaken';
  import type { TowerPrinter } from '../generated/TowerPrinter';
  import { card, jobName, need } from './need';

  let {
    printers,
    now,
    onprinters,
    onnew,
    oncamera,
    onbed,
    onfilament,
  }: {
    /** Every printer, as the live stream has them: what is shown of the
     *  member's own follows it. */
    printers: TowerPrinter[];
    now: Date;
    /** Every printer on the tower. */
    onprinters: () => void;
    /** Start a new print: the prints waiting (#52). */
    onnew: () => void;
    /** Watch a printer's camera, full screen. */
    oncamera: (id: string) => void;
    /** A printer with the member's print done on its bed. */
    onbed: (id: string) => void;
    /** The filament on the shelf (#77, #79), where POP reads it. */
    onfilament?: (() => void) | null;
  } = $props();

  /** The member's printers, by id, as POP last said. */
  let mineIds: string[] | null = $state(null);
  let told: Record<string, string> = $state({});
  let problem: string | null = $state(null);

  // Asked again as the printers change: a print starts, ends, or is cleared.
  $effect(() => {
    void printers.map((p) => `${p.id}:${p.state.status}:${p.state.job?.name ?? ''}`).join();
    let gone = false;
    (async () => {
      const a = await call<TowerPrinter[]>('GET', '/api/me/printing');
      if (gone) return;
      if (a.ok) mineIds = a.data.map((p) => p.id);
      else problem = a.error;
    })();
    return () => {
      gone = true;
    };
  });

  const mine = $derived((mineIds ?? []).map((id) => printers.find((p) => p.id === id)).filter((p): p is TowerPrinter => !!p));

  async function report(p: TowerPrinter) {
    const r = await call<ReportTaken>('POST', `/api/printers/${encodeURIComponent(p.id)}/report`, { note: '' });
    told[p.id] = r.ok
      ? r.data.told
        ? 'Told the group chat. Someone will take a look.'
        : 'Someone flagged it a moment ago: the group chat already knows.'
      : r.error;
  }
</script>

<div class="home" data-testid="member-home">
  <div class="body">
    <div class="prints">
      {#if mineIds === null}
        <p class="muted" role="status">Loading…</p>
      {:else if mine.length === 0}
        <section class="panel none" aria-label="Your print">
          <h2>Nothing printing for you right now</h2>
          <p class="muted">Send a print from your phone or laptop, then choose a printer for it here.</p>
        </section>
      {:else}
        {#each mine as p (p.id)}
          {@const w = card(p, now)}
          {@const n = need(p)}
          <section class="panel" aria-label="Your print on {p.name}" data-testid="your-print">
            {#if p.drawing}
              <!-- Their print as it builds (#95), turning while no one touches the kiosk. -->
              <PrintDrawing printer={p.id} now={p.drawing} size={220} turning>
                {#snippet fallback()}
                  <PrinterDrawing kind="open" body="var(--pop-sage)" nozzle="var(--pop-coral)" size={220} part label="{p.name}, {w.state}" />
                {/snippet}
              </PrintDrawing>
            {:else}
              <PrinterDrawing kind="open" body="var(--pop-sage)" nozzle="var(--pop-coral)" size={220} part label="{p.name}, {w.state}" />
            {/if}
            <div class="what">
              <span class="muted">Your print on {p.name}</span>
              <h2 use:sensitive={'file'}>{p.state.job ? jobName(p.state.job.name) : ''}</h2>
              {#if p.state.progress !== null || n === 'done'}
                <ProgressBar
                  value={n === 'done' ? 1 : (p.state.progress ?? 0)}
                  label="{p.name}: {w.left}"
                  height={20}
                  color={n === 'needs_hand' ? 'var(--pop-coral)' : n === 'done' ? 'var(--pop-butter)' : 'var(--pop-sage)'}
                  layer={n === 'needs_hand' ? '#e3957a' : n === 'done' ? 'var(--pop-butter)' : 'var(--pop-sage-layer)'}
                />
              {/if}
              <div class="under"><span>{w.left}</span><span class="muted">{w.right}</span></div>
              <div class="actions">
                {#if n === 'done'}
                  <Button variant="primary" onclick={() => onbed(p.id)}>Take it off the bed</Button>
                {:else if p.camera}
                  <Button variant="primary" onclick={() => oncamera(p.id)}>Watch camera</Button>
                {/if}
                {#if n !== 'done'}
                  <Button onclick={() => report(p)}>Something’s wrong</Button>
                {/if}
              </div>
              {#if told[p.id]}<p role="status">{told[p.id]}</p>{/if}
            </div>
          </section>
        {/each}
      {/if}
      {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    </div>
    <nav aria-label="Other things to do">
      <button type="button" class="tile" onclick={onnew}>
        <span class="mark" style:background="var(--pop-sage)" aria-hidden="true"></span>
        <span class="words"><span class="title">Start a new print</span><span class="muted">Choose one you’ve sent, and a printer for it</span></span>
      </button>
      <button type="button" class="tile" onclick={onprinters}>
        <span class="mark" style:background="var(--pop-butter)" aria-hidden="true"></span>
        <span class="words"><span class="title">Every printer</span><span class="muted">What each is doing, and which are free</span></span>
      </button>
      {#if onfilament}
        <button type="button" class="tile" onclick={onfilament}>
          <span class="mark" style:background="var(--pop-coral)" aria-hidden="true"></span>
          <span class="words"><span class="title">Filament</span><span class="muted">What’s on the shelf, and weighing a spool back in</span></span>
        </button>
      {/if}
    </nav>
  </div>
</div>

<style>
  .home {
    box-sizing: border-box;
    min-height: 100vh;
    padding: 120px 56px 40px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
  }
  .body {
    display: flex;
    gap: 24px;
    align-items: flex-start;
  }
  .prints {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 24px;
  }
  .panel {
    display: flex;
    gap: 30px;
    align-items: center;
    padding: 32px 30px;
    background: var(--pop-panel);
    border-radius: var(--pop-radius);
    box-shadow: var(--pop-shadow);
  }
  .panel.none {
    flex-direction: column;
    align-items: flex-start;
    gap: 12px;
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 16px;
    font-size: 19px;
  }
  h2 {
    margin: 0;
    font-size: 40px;
    font-weight: 600;
    line-height: 1.1;
    overflow-wrap: anywhere;
  }
  .none h2 {
    font-size: 30px;
  }
  .under {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-size: 22px;
  }
  .actions {
    display: flex;
    gap: 16px;
    flex-wrap: wrap;
  }
  .muted {
    color: var(--pop-muted);
  }
  p {
    margin: 0;
  }
  .problem {
    padding: 12px 16px;
    background: var(--pop-coral);
    color: var(--pop-ink);
    border-radius: 4px;
  }
  nav {
    width: 340px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .tile {
    display: flex;
    gap: 18px;
    align-items: center;
    min-height: 96px;
    padding: 0 24px;
    font: inherit;
    text-align: left;
    color: inherit;
    background: var(--pop-panel);
    border: 0;
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .tile:focus-visible {
    outline: 3px solid var(--pop-cream);
    outline-offset: 2px;
  }
  .mark {
    width: 56px;
    height: 56px;
    flex: none;
    box-sizing: border-box;
    border: 3px solid var(--pop-ink);
    border-radius: 4px;
  }
  .words {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .title {
    font-size: 21px;
    font-weight: 500;
  }
</style>
