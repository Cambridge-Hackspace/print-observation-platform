<script lang="ts">
  // "Members are asking for" (#81, round 6's requests): colors members want
  // the space to buy together, who backs each, and asking for one. Chipping
  // in money comes through the space's wishlist (#82).
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { sensitive } from '../feedback/sensitive';
  import type { FilamentRequest } from '../generated/FilamentRequest';
  import { backers, funding, materialsToOffer } from './asking';

  let {
    signedIn,
    materials = [],
    onsignin,
  }: {
    signedIn: boolean;
    /** The materials on the shelf, offered first when asking. */
    materials?: string[];
    onsignin: () => void;
  } = $props();

  let requests: FilamentRequest[] | null = $state(null);
  let problem: string | null = $state(null);
  let asking = $state(false);
  let material = $state('PLA');
  let color = $state('');
  let note = $state('');
  let busy = $state(false);

  async function load() {
    const a = await call<FilamentRequest[]>('GET', '/api/requests');
    if (a.ok) requests = a.data;
    else problem = a.error;
  }
  onMount(load);

  async function act(method: 'POST' | 'DELETE', path: string, body: object = {}) {
    busy = true;
    problem = null;
    const a = await call<unknown>(method, path, body);
    busy = false;
    if (!a.ok) problem = a.error;
    await load();
    return a.ok;
  }

  async function ask(e: SubmitEvent) {
    e.preventDefault();
    if (await act('POST', '/api/requests', { material, color, note })) {
      asking = false;
      color = '';
      note = '';
    }
  }

  const offered = $derived(materialsToOffer(materials));
  const when = (at: number) => new Date(at * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
</script>

<section class="requests" aria-labelledby="requests-title" data-testid="requests">
  <h2 id="requests-title">Members are asking for</h2>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if requests === null && !problem}
    <p class="muted" role="status">Loading…</p>
  {:else if requests && requests.length === 0}
    <p class="muted">No one has asked for a color yet.</p>
  {:else if requests}
    <ul>
      {#each requests as r (r.id)}
        <li data-testid="request">
          <div class="top">
            <span class="what">{r.color} {r.material}</span>
            {#if signedIn}
              {#if r.mine && r.supporters.length === 1}
                <button type="button" class="small" disabled={busy} onclick={() => act('DELETE', `/api/requests/${r.id}`)}>Withdraw</button>
              {:else if r.mine}
                <button type="button" class="small on" disabled={busy} aria-pressed="true" onclick={() => act('DELETE', `/api/requests/${r.id}/support`)}>You want it too</button>
              {:else}
                <button type="button" class="small" disabled={busy} aria-pressed="false" onclick={() => act('POST', `/api/requests/${r.id}/support`)}>Me too</button>
              {/if}
            {/if}
          </div>
          {#if r.note}<p class="note">{r.note}</p>{/if}
          {#if r.throne_item}
            {@const f = funding(r)}
            <p class="small wish" data-testid="on-wishlist">{f.words}</p>
            {#if f.fraction !== null}
              <div class="bar" role="progressbar" aria-label="Chipped in for {r.color} {r.material}" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(f.fraction * 100)}>
                <i style:width="{f.fraction * 100}%"></i>
              </div>
            {/if}
          {/if}
          <p class="muted small"><span use:sensitive={'name'}>{backers(r.supporters)}</span> · asked {when(r.asked_at)}</p>
        </li>
      {/each}
    </ul>
  {/if}

  {#if !signedIn}
    <button type="button" class="link" onclick={onsignin}>Sign in to ask for a color</button>
  {:else if !asking}
    <button type="button" class="action" onclick={() => (asking = true)}>Ask for a color</button>
  {:else}
    <form onsubmit={ask} data-testid="ask">
      <label for="ask-material">Material</label>
      <select id="ask-material" bind:value={material}>
        {#each offered as m (m)}<option value={m}>{m}</option>{/each}
      </select>
      <label for="ask-color">Color</label>
      <input id="ask-color" type="text" bind:value={color} maxlength="60" required placeholder="Silk copper" />
      <label for="ask-note">Note <span class="muted">(optional)</span></label>
      <textarea id="ask-note" bind:value={note} maxlength="280" rows="2" placeholder="What it’s for"></textarea>
      <div class="row">
        <button type="submit" class="action" disabled={busy || color.trim() === ''}>Ask</button>
        <button type="button" class="link" onclick={() => (asking = false)}>Cancel</button>
      </div>
    </form>
  {/if}
  <p class="muted small">Black and white PLA are bought by the space. Other colors are bought together: once a request is fully chipped in, a printer admin orders it.</p>
</section>

<style>
  .requests {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 20px;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px 14px;
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .what {
    font-size: 17px;
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .note {
    font-size: 15px;
    overflow-wrap: anywhere;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  label {
    font-size: 15px;
  }
  input,
  select,
  textarea {
    font: inherit;
    font-size: 17px;
    padding: 10px;
    color: var(--pop-text);
    background: var(--pop-ground);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
    min-width: 0;
  }
  .row {
    display: flex;
    gap: 14px;
    align-items: center;
  }
  .action,
  .small {
    font: inherit;
    font-weight: 500;
    color: var(--pop-text);
    background: var(--pop-panel);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .action {
    align-self: flex-start;
    font-size: 17px;
    height: 48px;
    padding: 0 20px;
  }
  .small {
    flex: none;
    font-size: 15px;
    padding: 6px 12px;
  }
  .small.on {
    border-color: var(--pop-sage);
  }
  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .link {
    align-self: flex-start;
    font: inherit;
    color: var(--pop-butter);
    background: none;
    border: 0;
    padding: 0;
    cursor: pointer;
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
  .wish {
    color: var(--pop-sage);
  }
  .bar {
    height: 10px;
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
</style>
