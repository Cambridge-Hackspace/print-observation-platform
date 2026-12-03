<script lang="ts">
  // "Not enough filament" (#54, round 6): a print needs more than the spool
  // on the printer has. What it needs and what is left, and three ways on:
  // a spool that has enough, another color, or chipping in for more.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { Button, Spool } from '../design';
  import { PLAIN, weight } from '../filament/stock';
  import type { Filament } from '../generated/Filament';
  import type { FilamentShort } from '../generated/FilamentShort';
  import type { Spool as SpoolT } from '../generated/Spool';
  import type { Wishlist } from '../generated/Wishlist';
  import Qr from './Qr.svelte';
  import { enoughFor } from './spools';

  let {
    job,
    printer,
    short,
    busy = false,
    onuse,
    onpick,
    onclose,
  }: {
    /** The print, as people say it. */
    job: string;
    printer: string;
    short: FilamentShort;
    busy?: boolean;
    /** Print from this spool instead. */
    onuse: (spool: string) => void;
    /** Choose another color, from every spool. */
    onpick: () => void;
    onclose: () => void;
  } = $props();

  let spools: SpoolT[] | null = $state(null);
  let wishlist: string | null = $state(null);
  let asked: string | null = $state(null);
  let problem: string | null = $state(null);

  onMount(async () => {
    const f = await call<Filament>('GET', '/api/filament');
    if (f.ok) spools = f.data.spools;
    else problem = f.error;
  });

  const enough = $derived(spools ? enoughFor(spools, short) : []);
  const what = $derived([short.color, short.material].filter(Boolean).join(' '));

  async function chipIn() {
    problem = null;
    const a = await call<unknown>('POST', '/api/requests', { material: short.material ?? '', color: short.color ?? '' });
    if (!a.ok) {
      problem = a.error;
      return;
    }
    asked = `You’ve asked for more ${what}. Members can chip in for it on the space’s wishlist.`;
    const w = await call<Wishlist>('GET', '/api/wishlist');
    if (w.ok) wishlist = w.data.url;
  }
</script>

<div class="scrim">
  <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="short-title" data-testid="not-enough">
    <h2 id="short-title">{job} needs about {weight(short.needed)}. The spool on the {printer} has about {weight(short.left)}.</h2>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}

    <div class="ways">
      {#if spools === null && !problem}
        <p class="muted" role="status">Looking at the shelf…</p>
      {/if}
      {#each enough as s (s.id)}
        <div class="way" data-testid="enough-spool">
          <Spool color={s.swatch ?? PLAIN} frac={Math.min(1, s.grams / 1000)} size={52} label="{s.color ?? ''} {s.material ?? ''}" />
          <span class="words">
            <span class="title">Print it from {s.name}</span>
            <span class="muted">{weight(s.grams)} on the shelf · same settings</span>
          </span>
          <Button variant="primary" disabled={busy} onclick={() => onuse(s.id)}>Use it</Button>
        </div>
      {/each}
      {#if spools !== null && enough.length === 0}
        <p class="muted" data-testid="none-enough">No spool of {short.material ?? 'this'} on the shelf has enough.</p>
      {/if}

      <div class="way">
        <span class="words">
          <span class="title">Pick another color</span>
          <span class="muted">Any spool of {short.material ?? 'its material'} on the shelf</span>
        </span>
        <Button onclick={onpick}>Choose a spool</Button>
      </div>

      <div class="way">
        <span class="words">
          <span class="title">Chip in for more {what}</span>
          <span class="muted">Ask the space for it, or back the request if someone has</span>
        </span>
        <Button disabled={asked !== null} onclick={chipIn}>Chip in</Button>
      </div>
      {#if asked}
        <div class="asked" role="status">
          {#if wishlist}<Qr text={wishlist} size={88} label="The space’s wishlist, to chip in on" />{/if}
          <span>{asked}</span>
        </div>
      {/if}
    </div>

    <div class="row"><Button variant="secondary" onclick={onclose}>Back to the printers</Button></div>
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
    width: min(820px, calc(100vw - 48px));
    max-height: calc(100vh - 80px);
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 28px 30px;
    background: var(--pop-panel);
    color: var(--pop-text);
    font-family: var(--pop-font);
    border: 2.5px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: var(--pop-shadow);
  }
  h2 {
    margin: 0;
    font-size: 34px;
    font-weight: 600;
    line-height: 1.15;
    text-wrap: balance;
  }
  p {
    margin: 0;
  }
  .ways {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .way {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 14px 18px;
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
  }
  .words {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
    min-width: 0;
  }
  .title {
    font-size: 21px;
    font-weight: 600;
  }
  .asked {
    display: flex;
    gap: 14px;
    align-items: center;
    font-size: 17px;
  }
  .row {
    display: flex;
    justify-content: flex-end;
  }
  .muted {
    color: var(--pop-muted);
  }
  .problem {
    color: var(--pop-coral);
  }
</style>
