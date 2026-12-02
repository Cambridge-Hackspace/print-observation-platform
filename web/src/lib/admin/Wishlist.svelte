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
  import { centsFrom, dollarsOf } from './money';

  let requests: FilamentRequest[] | null = $state(null);
  let problem: string | null = $state(null);
  let confirmed: string | null = $state(null);
  /** What is typed for each request, while it is. */
  let items: Record<number, string> = $state({});
  let goals: Record<number, string> = $state({});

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
  }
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
