<script lang="ts">
  // "Which spool is on the printer?" (#78): asked as a print is sent, so POP
  // takes what it uses from that spool in BAM!. The spools of the print's
  // material come first, the one the last print there used chosen already.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { Button, Spool } from '../design';
  import { PLAIN, weight } from '../filament/stock';
  import type { Filament } from '../generated/Filament';
  import type { PrinterSpool } from '../generated/PrinterSpool';
  import type { Spool as SpoolT } from '../generated/Spool';
  import { forMaterials } from './spools';

  let {
    printer,
    materials,
    busy = false,
    onpick,
    oncancel,
  }: {
    printer: { id: string; name: string };
    /** What the print is sliced for: PLA, PETG. Empty when it doesn't say. */
    materials: string[];
    busy?: boolean;
    onpick: (spool: string) => void;
    oncancel: () => void;
  } = $props();

  let spools: SpoolT[] | null = $state(null);
  let last: string | null = $state(null);
  let chosen: string | null = $state(null);
  let problem: string | null = $state(null);

  onMount(async () => {
    const [f, s] = await Promise.all([
      call<Filament>('GET', '/api/filament'),
      call<PrinterSpool>('GET', `/api/printers/${encodeURIComponent(printer.id)}/spool`),
    ]);
    if (!f.ok) {
      problem = f.error;
      return;
    }
    spools = f.data.spools;
    last = s.ok ? s.data.spool : null;
    const fits = forMaterials(spools, materials);
    chosen = fits.find((x) => x.id === last)?.id ?? (fits.length === 1 ? fits[0]!.id : null);
  });

  const shown = $derived(spools ? forMaterials(spools, materials) : null);
</script>

<div class="scrim">
  <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="spool-title" data-testid="spool-picker">
    <h2 id="spool-title">Which spool is on the {printer.name}?</h2>
    <p class="muted">POP takes what the print uses from it in BAM!.</p>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    {#if shown === null && !problem}
      <p class="muted" role="status">Loading…</p>
    {:else if shown}
      {#if shown.length === 0}
        <p class="muted" data-testid="no-spools">There’s no {materials.join(' and ') || 'filament'} on the shelf.</p>
      {/if}
      <div class="spools" role="radiogroup" aria-label="Spools">
        {#each shown as s (s.id)}
            <button
              type="button"
              role="radio"
              aria-checked={chosen === s.id}
              data-testid="spool"
              onclick={() => (chosen = s.id)}
            >
              <Spool color={s.swatch ?? PLAIN} frac={Math.min(1, s.grams / 1000)} size={44} label="{s.color ?? ''} {s.material ?? ''}" />
              <span class="what">
                <span class="name">{s.name}</span>
                <span class="muted small">{[s.material, s.color, weight(s.grams)].filter(Boolean).join(' · ')}{s.id === last ? ' · on it last time' : ''}</span>
              </span>
            </button>
        {/each}
      </div>
    {/if}
    <div class="row">
      <Button variant="secondary" onclick={oncancel}>Cancel</Button>
      <Button variant="primary" disabled={chosen === null || busy} onclick={() => chosen && onpick(chosen)}>{busy ? 'Sending…' : 'Print from this spool'}</Button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgb(18 26 20 / 0.7);
    z-index: 10;
  }
  .sheet {
    box-sizing: border-box;
    width: min(720px, calc(100vw - 48px));
    max-height: calc(100vh - 80px);
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 26px 28px;
    background: var(--pop-panel);
    color: var(--pop-text);
    font-family: var(--pop-font);
    border: 2.5px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: var(--pop-shadow);
  }
  h2 {
    margin: 0;
    font-size: 26px;
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .spools {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }
  .spools button {
    width: 100%;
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
  .spools button[aria-checked='true'] {
    outline: 3px solid var(--pop-butter);
    outline-offset: -3px;
  }
  .spools button:focus-visible {
    outline: 3px solid var(--pop-butter);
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
  .small {
    font-size: 14px;
  }
  .muted {
    color: var(--pop-muted);
  }
  .problem {
    color: var(--pop-coral);
  }
  .row {
    display: flex;
    justify-content: flex-end;
    gap: 12px;
  }
</style>
