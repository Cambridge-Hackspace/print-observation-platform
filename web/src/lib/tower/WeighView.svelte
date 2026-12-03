<script lang="ts">
  // "Weigh a spool back in" (#79): which spool is going back on the shelf,
  // and what the scale says. BAM! is told what is on it, correcting the
  // difference between what slicers estimate and what prints used.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { Button, Icon, Spool } from '../design';
  import { PLAIN, weight } from '../filament/stock';
  import type { Filament } from '../generated/Filament';
  import type { Spool as SpoolT } from '../generated/Spool';
  import { filament, press } from './weigh';

  let { onback }: { onback: () => void } = $props();

  let spools: SpoolT[] | null = $state(null);
  let chosen: SpoolT | null = $state(null);
  let digits = $state('');
  let withSpool = $state(false);
  let busy = $state(false);
  let problem: string | null = $state(null);
  let done: string | null = $state(null);

  onMount(async () => {
    const f = await call<Filament>('GET', '/api/filament');
    if (f.ok) spools = f.data.spools;
    else problem = f.error;
  });

  function choose(s: SpoolT) {
    chosen = s;
    digits = '';
    withSpool = s.tare !== null;
    problem = null;
  }

  const net = $derived.by(() => {
    const c: SpoolT | null = chosen;
    return c === null ? null : filament(digits, withSpool, c.tare);
  });
  const KEYS = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '', '0', '⌫'];

  async function weighIn() {
    if (!chosen || net === null) return;
    busy = true;
    const a = await call<SpoolT>('POST', `/api/filament/${encodeURIComponent(chosen.id)}/weigh`, {
      grams: Number(digits),
      with_spool: withSpool,
    });
    busy = false;
    if (a.ok) {
      done = `${a.data.name} is ${weight(a.data.grams)}. BAM! has it.`;
      chosen = null;
    } else {
      problem = a.error;
    }
  }
</script>

<div class="weigh" data-testid="weigh">
  <header>
    <Button variant="secondary" aria-label="Back to the shelf" onclick={() => (chosen ? (chosen = null) : onback())}><Icon name="back" size={30} /></Button>
    <h1>Weigh a spool back in</h1>
  </header>
  {#if done}<p class="done" role="status">{done}</p>{/if}
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}

  {#if chosen === null}
    <main class="panel">
      <h2>Which spool is going back on the shelf?</h2>
      {#if spools === null && !problem}
        <p class="muted" role="status">Loading…</p>
      {:else if spools}
        <div class="spools">
          {#each spools as s (s.id)}
            <button type="button" data-testid="weigh-spool" onclick={() => choose(s)}>
              <Spool color={s.swatch ?? PLAIN} frac={Math.min(1, s.grams / 1000)} size={44} label="{s.color ?? ''} {s.material ?? ''}" />
              <span class="what">
                <span class="name">{s.name}</span>
                <span class="muted small">{[s.material, s.color].filter(Boolean).join(' · ')} · was {weight(s.grams)}</span>
              </span>
            </button>
          {:else}
            <p class="muted">Nothing on the shelf yet.</p>
          {/each}
        </div>
      {/if}
    </main>
  {:else}
    <main class="panel scale">
      <div class="left">
        <h2>{chosen.name}</h2>
        <p class="muted">Put it on the scale. What does it say?</p>
        <output class="reading" data-testid="reading" aria-live="polite">{digits === '' ? '–' : digits} g</output>
        <label class="reel">
          <input type="checkbox" bind:checked={withSpool} disabled={chosen.tare === null} />
          On its reel{chosen.tare !== null ? `: take off the empty spool’s ${weight(chosen.tare)}` : ''}
        </label>
        {#if chosen.tare === null}
          <p class="muted small">BAM! doesn’t say what this spool weighs empty, so weigh the filament alone.</p>
        {/if}
        <p class="net" data-testid="net">
          {#if net !== null}That’s {weight(net)} of filament.{:else if digits !== '' && withSpool}That’s less than the empty spool weighs.{/if}&#8203;
        </p>
        <Button variant="primary" disabled={net === null || busy} onclick={weighIn}>{busy ? 'Telling BAM!…' : 'Weigh it in'}</Button>
      </div>
      <div class="pad" role="group" aria-label="Keypad">
        {#each KEYS as k, i (i)}
          {#if k === ''}
            <span></span>
          {:else}
            <button type="button" aria-label={k === '⌫' ? 'Delete' : k} onclick={() => (digits = press(digits, k))}>{k}</button>
          {/if}
        {/each}
      </div>
    </main>
  {/if}
</div>

<style>
  .weigh {
    box-sizing: border-box;
    height: 100vh;
    display: flex;
    flex-direction: column;
    gap: 18px;
    /* Signed in to weigh: the signed-in bar takes the top. */
    padding: 120px 56px 32px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
    overflow: auto;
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
    font-size: 24px;
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 24px 26px;
    background: var(--pop-panel);
    border: 2.5px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: var(--pop-shadow);
  }
  .spools {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
  }
  .spools button {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    font: inherit;
    color: inherit;
    text-align: left;
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .name {
    font-size: 17px;
    font-weight: 500;
  }
  .scale {
    flex-direction: row;
    gap: 40px;
    align-items: flex-start;
  }
  .left {
    display: flex;
    flex-direction: column;
    gap: 14px;
    flex: 1;
    min-width: 0;
  }
  .reading {
    font-size: 64px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .reel {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 18px;
  }
  .reel input {
    width: 26px;
    height: 26px;
  }
  .net {
    font-size: 20px;
    min-height: 26px;
  }
  .pad {
    display: grid;
    grid-template-columns: repeat(3, 88px);
    gap: 10px;
  }
  .pad button {
    height: 72px;
    font: inherit;
    font-size: 28px;
    color: var(--pop-text);
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: 3px 3px 0 var(--pop-ink);
    cursor: pointer;
  }
  button:focus-visible {
    outline: 3px solid var(--pop-butter);
    outline-offset: 2px;
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 14px;
  }
  .problem {
    color: var(--pop-coral);
  }
  .done {
    color: var(--pop-sage);
    font-size: 18px;
  }
</style>
