<script lang="ts">
  // "Your prints waiting here" (#52, round 6): what the member sent from a
  // phone or laptop, each with what POP read from it and which printers it
  // was sliced for. Nothing prints until they choose one here (#53).
  import { onMount } from 'svelte';
  import { sensitive } from '../feedback/sensitive';
  import { call } from '../api';
  import { Button, Icon } from '../design';
  import type { Print } from '../generated/Print';
  import type { PrintPrinter } from '../generated/PrintPrinter';
  import { ago } from '../admin/kiosks';
  import { facts } from '../phone/waiting';
  import { jobName, list } from './need';

  let {
    onback,
    onchoose,
  }: {
    onback: () => void;
    /** Choose a printer for this print. */
    onchoose: (p: Print) => void;
  } = $props();

  let prints: Print[] | null = $state(null);
  let fits: Record<string, PrintPrinter[]> = $state({});
  let problem: string | null = $state(null);
  let now = $state(Date.now());

  onMount(async () => {
    const a = await call<Print[]>('GET', '/api/prints');
    now = Date.now();
    if (!a.ok) {
      problem = a.error;
      return;
    }
    prints = a.data.filter((p) => p.expired_at === null);
    for (const p of prints) {
      const f = await call<PrintPrinter[]>('GET', `/api/prints/${encodeURIComponent(p.id)}/printers`);
      if (f.ok) fits[p.id] = f.data;
    }
  });

  const sliced = (p: Print) => {
    const f = fits[p.id];
    if (!f) return null;
    const ok = f.filter((x) => x.fits);
    return ok.length > 0
      ? { ok: true, words: `Sliced for ${list(ok.map((x) => x.name))}` }
      : { ok: false, words: 'Sliced for a printer that isn’t here: you can still choose one' };
  };
</script>

<div class="waiting" data-testid="waiting">
  <header>
    <Button variant="secondary" aria-label="Back to your prints" onclick={onback}><Icon name="back" size={30} /></Button>
    <h1>Your prints waiting here</h1>
  </header>
  <p class="muted lead">Sent from your phone or laptop. Nothing prints until you choose it here.</p>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if prints === null && !problem}
    <p class="muted" role="status">Loading…</p>
  {:else if prints && prints.length === 0}
    <section class="panel">
      <h2>Nothing waiting</h2>
      <p class="muted">Open POP on your phone or laptop to send a print, or add the tower to your slicer.</p>
    </section>
  {:else if prints}
    <ul>
      {#each prints as p (p.id)}
        {@const s = sliced(p)}
        <li class="panel" data-testid="waiting-print">
          <div class="thumb">
            {#if p.plates[0]?.has_thumbnail}
              <img src="/api/prints/{encodeURIComponent(p.id)}/plates/{p.plates[0].index}/thumbnail" alt="" width="96" height="80" />
            {/if}
          </div>
          <div class="what">
            <span class="name" use:sensitive={'file'}>{jobName(p.filename.replace(/\.gcode\.3mf$/i, '.gcode'))}</span>
            {#if p.plates[0]}<span class="meta">{facts(p.plates[0]).slice(0, 3).join(' · ')}</span>{/if}
            <span class="muted small">Sent {ago(p.created_at, now)}</span>
          </div>
          <div class="state">
            {#if s}<span class={s.ok ? 'ok' : 'warn'}>{s.words}</span>{/if}
            <Button variant="primary" onclick={() => onchoose(p)}>Choose a printer</Button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .waiting {
    box-sizing: border-box;
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding: 120px 56px 40px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
  }
  header {
    display: flex;
    align-items: center;
    gap: 18px;
  }
  h1 {
    margin: 0;
    font-size: 32px;
    font-weight: 600;
  }
  h2 {
    margin: 0;
    font-size: 26px;
  }
  .lead {
    margin: -8px 0 0;
    font-size: 19px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .panel {
    display: flex;
    align-items: center;
    gap: 24px;
    padding: 20px 24px;
    background: var(--pop-panel);
    border-radius: var(--pop-radius);
  }
  section.panel {
    flex-direction: column;
    align-items: flex-start;
  }
  .thumb {
    width: 120px;
    height: 104px;
    flex: none;
    display: grid;
    place-items: center;
    background: var(--pop-panel-2);
    border-radius: 4px;
  }
  .thumb img {
    max-width: 100%;
    object-fit: contain;
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .name {
    font-size: 26px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .meta {
    font-size: 18px;
  }
  .state {
    width: 300px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: flex-end;
    text-align: right;
  }
  .ok {
    color: var(--pop-sage);
    font-size: 16px;
  }
  .warn {
    color: var(--pop-coral);
    font-size: 16px;
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 15px;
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
</style>
