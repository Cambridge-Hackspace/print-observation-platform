<script lang="ts">
  // "Members are asking for" at the tower (#57, round 6's filament screen):
  // the colors asked for, what is chipped in for each, the wishlist to chip
  // in on as a QR code, and, signed in, backing one or asking for a color
  // on the tower's own keyboard.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { Button } from '../design';
  import { sensitive } from '../feedback/sensitive';
  import type { FilamentRequest } from '../generated/FilamentRequest';
  import type { Wishlist } from '../generated/Wishlist';
  import { backers, funding, materialsToOffer } from '../phone/asking';
  import Keyboard from './Keyboard.svelte';
  import Qr from './Qr.svelte';
  import { since } from './shelf';

  let {
    signedIn,
    materials = [],
    now = new Date(),
  }: {
    signedIn: boolean;
    /** The shelf's materials, offered first when asking. */
    materials?: string[];
    now?: Date;
  } = $props();

  let requests: FilamentRequest[] | null = $state(null);
  let wishlist: string | null = $state(null);
  let problem: string | null = $state(null);
  let asking = $state(false);
  let material = $state('PLA');
  let color = $state('');
  let busy = $state(false);

  async function load() {
    const a = await call<FilamentRequest[]>('GET', '/api/requests');
    if (a.ok) requests = a.data.filter((r) => r.received_at === null);
    else problem = a.error;
  }
  onMount(async () => {
    await load();
    const w = await call<Wishlist>('GET', '/api/wishlist');
    if (w.ok) wishlist = w.data.url;
  });

  async function act(method: 'POST' | 'DELETE', path: string, body: object = {}) {
    busy = true;
    problem = null;
    const a = await call<unknown>(method, path, body);
    busy = false;
    if (!a.ok) problem = a.error;
    await load();
    return a.ok;
  }

  async function ask() {
    if (await act('POST', '/api/requests', { material, color })) {
      asking = false;
      color = '';
    }
  }

  const offered = $derived(materialsToOffer(materials));
</script>

<aside class="requests" aria-labelledby="asking-title" data-testid="shelf-requests">
  <h2 id="asking-title">Members are asking for</h2>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}

  {#if asking}
    <div class="ask" data-testid="kiosk-ask">
      <div class="materials" role="radiogroup" aria-label="Material">
        {#each offered as m (m)}
          <button type="button" role="radio" aria-checked={material === m} onclick={() => (material = m)}>{m}</button>
        {/each}
      </div>
      <p class="typed" aria-live="polite"><span class="muted">Color:</span> {color || '…'}</p>
      <Keyboard bind:value={color} label="Keyboard, typing the color" />
      <div class="row">
        <Button variant="secondary" onclick={() => (asking = false)}>Cancel</Button>
        <Button variant="primary" disabled={busy || color.trim() === ''} onclick={ask}>Ask for {color.trim() || 'it'}</Button>
      </div>
    </div>
  {:else}
    {#if requests && requests.length === 0}
      <p class="muted">No one has asked for a color yet.</p>
    {/if}
    {#each requests ?? [] as r (r.id)}
      {@const f = funding(r)}
      <div class="tile" data-testid="shelf-request">
        <div class="top">
          <div class="what">
            <span class="name">{r.color} {r.material}</span>
            <span class="muted small"><span use:sensitive={'name'}>{backers(r.supporters)}</span>, {since(r.asked_at, now)}</span>
          </div>
          {#if signedIn}
            {#if r.mine}
              <span class="mine small">You asked</span>
            {:else}
              <Button size="sm" disabled={busy} onclick={() => act('POST', `/api/requests/${r.id}/support`)}>Me too</Button>
            {/if}
          {/if}
        </div>
        {#if r.throne_item}
          {#if f.fraction !== null}
            <div class="bar" role="progressbar" aria-label="Chipped in for {r.color} {r.material}" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(f.fraction * 100)}>
              <i style:width="{f.fraction * 100}%"></i>
            </div>
          {/if}
          <span class="small funding">{f.words}</span>
        {/if}
      </div>
    {/each}

    {#if signedIn}
      <Button variant="primary" onclick={() => (asking = true)}>Ask for a color</Button>
    {:else}
      <p class="muted">Tap your card to ask for a color, or to back one.</p>
    {/if}
    {#if wishlist}
      <div class="chip-in" data-testid="wishlist">
        <Qr text={wishlist} size={88} label="The space’s wishlist, to chip in on" />
        <span>Chip in on the space’s wishlist: scan this with your phone.</span>
      </div>
    {/if}
    <p class="muted small">Black and white PLA are bought by the space. Other colors are bought together: once a request is fully chipped in, a printer admin orders it.</p>
  {/if}
</aside>

<style>
  .requests {
    display: flex;
    flex-direction: column;
    gap: 14px;
    width: 400px;
    flex: none;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 24px;
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .tile {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .name {
    font-size: 18px;
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .bar {
    height: 12px;
    border: 2px solid var(--pop-ink);
    border-radius: 3px;
    background: var(--pop-soil);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--pop-butter);
  }
  .funding {
    font-variant-numeric: tabular-nums;
  }
  .mine {
    color: var(--pop-sage);
  }
  .chip-in {
    display: flex;
    gap: 14px;
    align-items: center;
    font-size: 16px;
  }
  .ask {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .materials {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .materials button {
    font: inherit;
    font-size: 17px;
    padding: 8px 14px;
    color: var(--pop-text);
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .materials button[aria-checked='true'] {
    outline: 3px solid var(--pop-butter);
    outline-offset: -3px;
  }
  .typed {
    font-size: 22px;
  }
  .row {
    display: flex;
    gap: 12px;
    justify-content: flex-end;
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 14.5px;
  }
  .problem {
    color: var(--pop-coral);
  }
</style>
