<script lang="ts">
  // Linking requests to the Throne wishlist (#82): each color members ask
  // for, and the item on the space's Throne wishlist it is for, by its exact
  // name, with what it costs. Throne's webhooks name an item and carry no
  // id, so the name is the link.
  import { onMount } from 'svelte';
  import { Button } from '../design';
  import { call } from '../api';
  import { sensitive } from '../feedback/sensitive';
  import type { FilamentRequest } from '../generated/FilamentRequest';
  import type { UnmatchedItem } from '../generated/UnmatchedItem';
  import type { Filament } from '../generated/Filament';
  import type { Spool } from '../generated/Spool';
  import { centsFrom, dollarsOf } from './money';
  import { dollars } from '../phone/asking';

  let requests: FilamentRequest[] | null = $state(null);
  let problem: string | null = $state(null);
  let confirmed: string | null = $state(null);
  /** What is typed for each request, while it is. */
  let items: Record<number, string> = $state({});
  let goals: Record<number, string> = $state({});
  /** Throne's payments no request took (#84), and the request chosen for
   *  each item, while chosen. */
  let waiting: UnmatchedItem[] = $state([]);
  let chosenFor: Record<string, string> = $state({});
  /** The spools on the shelf, and what is chosen and typed for each
   *  request that came (#85). */
  let spools: Spool[] = $state([]);
  let cameAs: Record<number, string> = $state({});
  let cameGrams: Record<number, string> = $state({});

  async function load() {
    const a = await call<FilamentRequest[]>('GET', '/api/requests');
    if (!a.ok) {
      problem = a.error;
      return;
    }
    requests = a.data;
    for (const r of a.data) {
      items[r.id] = r.throne_item ?? '';
      goals[r.id] = r.goal_cents === null ? '' : dollarsOf(r.goal_cents);
    }
    const w = await call<UnmatchedItem[]>('GET', '/api/admin/throne/unmatched');
    if (w.ok) waiting = w.data;
    const f = await call<Filament>('GET', '/api/filament');
    if (f.ok) spools = f.data.spools;
  }

  async function order(r: FilamentRequest) {
    problem = null;
    confirmed = null;
    const a = await call<FilamentRequest>('POST', `/api/admin/requests/${r.id}/ordered`, {});
    if (a.ok) confirmed = `${a.data.color} ${a.data.material} is ordered.`;
    else problem = a.error;
    await load();
  }

  async function came(r: FilamentRequest) {
    problem = null;
    confirmed = null;
    const typed = (cameGrams[r.id] ?? '').trim();
    if (typed !== '' && !/^\d+$/.test(typed)) {
      problem = 'Give the grams that came as a whole number, or leave it empty for a new spool.';
      return;
    }
    const body = typed === '' ? { spool: cameAs[r.id] } : { spool: cameAs[r.id], grams: Number(typed) };
    const a = await call<FilamentRequest>('POST', `/api/admin/requests/${r.id}/received`, body);
    if (a.ok) confirmed = `${a.data.color} ${a.data.material} is on the shelf. Everyone who asked for it is told.`;
    else problem = a.error;
    await load();
  }

  async function take(item: string) {
    problem = null;
    confirmed = null;
    const id = Number(chosenFor[item]);
    const a = await call<FilamentRequest>('POST', '/api/admin/throne/unmatched/link', { item_name: item, request: id });
    if (a.ok) confirmed = `What came for “${item}” is ${a.data.color} ${a.data.material}’s now.`;
    else problem = a.error;
    await load();
  }
  const day = (at: number) => new Date(at * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
  onMount(load);

  async function save(r: FilamentRequest, unlink = false) {
    problem = null;
    confirmed = null;
    const goal = centsFrom(goals[r.id] ?? '');
    if (!unlink && goal === undefined) {
      problem = 'Give the goal in dollars and cents, like 22.00, or leave it empty.';
      return;
    }
    const body = unlink ? { item: null, goal_cents: null } : { item: items[r.id] ?? '', goal_cents: goal ?? null };
    const a = await call<FilamentRequest>('PUT', `/api/admin/requests/${r.id}/throne`, body);
    if (a.ok) {
      confirmed = a.data.throne_item
        ? `${a.data.color} ${a.data.material} is linked to “${a.data.throne_item}”.`
        : `${a.data.color} ${a.data.material} is on no wishlist item.`;
    } else problem = a.error;
    await load();
  }
</script>

<section class="wishlist" aria-labelledby="wishlist-title" data-testid="wishlist">
  <h2 id="wishlist-title">Requests and the wishlist</h2>
  <p class="muted">Link each request to its item on the space’s Throne wishlist, by the item’s name exactly as it is there, and what it costs. Throne tells POP what is chipped in by the item’s name, so a request whose item is renamed on Throne stops hearing until it is linked again.</p>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if confirmed}<p role="status">{confirmed}</p>{/if}
  {#if requests && requests.length === 0}
    <p class="muted">No one has asked for a color.</p>
  {:else if requests}
    <ul>
      {#each requests as r (r.id)}
        <li data-testid="wishlist-request">
          <div class="what">
            <span class="name">{r.color} {r.material}</span>
            <span class="muted small">Asked by <span use:sensitive={'name'}>{r.asked_by}</span> · {r.supporters.length} backing</span>
          </div>
          <label class="item">Throne item<input type="text" bind:value={items[r.id]} maxlength="200" placeholder="Its name on the wishlist" /></label>
          <label class="goal">Goal, $<input type="text" inputmode="decimal" bind:value={goals[r.id]} placeholder="22.00" /></label>
          <div class="buttons">
            <Button size="sm" onclick={() => save(r)}>Save</Button>
            {#if r.throne_item}<Button size="sm" variant="secondary" onclick={() => save(r, true)}>Unlink</Button>{/if}
          </div>
          {#if r.received_at !== null}
            <p class="state muted small" data-testid="request-state">On the shelf</p>
          {:else if r.ordered_at !== null}
            <div class="came" data-testid="request-state">
              <label>Came as<select bind:value={cameAs[r.id]}>
                <option value="">Choose the spool…</option>
                {#each spools as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
              </select></label>
              <label>Grams, if added to it<input type="text" inputmode="numeric" bind:value={cameGrams[r.id]} placeholder="new spool" /></label>
              <Button size="sm" disabled={!cameAs[r.id]} onclick={() => came(r)}>Received</Button>
            </div>
          {:else if r.funded_at !== null}
            <div class="came" data-testid="request-state">
              <span class="muted small">Fully chipped in</span>
              <Button size="sm" onclick={() => order(r)}>Ordered</Button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if waiting.length > 0}
    <h3>Payments that match no request</h3>
    <p class="muted">Throne named an item no request is linked to: a new item, or one renamed on Throne. Nothing is lost. Choose its request, and what came is counted, as what comes next will be.</p>
    <ul>
      {#each waiting as w (w.item_name ?? '')}
        <li class="waiting" data-testid="unmatched">
          <div class="what">
            <span class="name">{w.item_name ?? 'No item named'}</span>
            <span class="muted small">{w.events} {w.events === 1 ? 'payment' : 'payments'} · {dollars(w.cents)}{w.funded ? ' · funded' : ''} · last {day(w.last_at)}</span>
          </div>
          {#if w.item_name !== null && requests && requests.length > 0}
            {@const item = w.item_name}
            <label class="item">Its request
              <select bind:value={chosenFor[item]}>
                <option value="">Choose…</option>
                {#each requests as r (r.id)}<option value={String(r.id)}>{r.color} {r.material}</option>{/each}
              </select>
            </label>
            <div class="buttons"><Button size="sm" disabled={!chosenFor[item]} onclick={() => take(item)}>Link</Button></div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .wishlist {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 600;
  }
  h3 {
    margin: 8px 0 0;
    font-size: 18px;
    font-weight: 600;
  }
  .came,
  .state {
    grid-column: 1 / -1;
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: end;
    margin: 0;
  }
  li.waiting {
    grid-template-columns: minmax(10rem, 2fr) minmax(12rem, 2fr) auto;
  }
  select {
    font: inherit;
    padding: 8px;
    color: var(--pop-text);
    background: var(--pop-ground);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
  }
  p {
    margin: 0;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: minmax(10rem, 1fr) minmax(14rem, 2fr) 8rem auto;
    gap: 12px;
    align-items: end;
    padding: 12px 14px;
    background: var(--pop-panel-2);
    border-radius: var(--pop-radius);
  }
  @media (max-width: 760px) {
    li {
      grid-template-columns: 1fr;
    }
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .name {
    font-weight: 500;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 14px;
  }
  input {
    font: inherit;
    padding: 8px;
    color: var(--pop-text);
    background: var(--pop-ground);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
    min-width: 0;
  }
  .buttons {
    display: flex;
    gap: 8px;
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
</style>
