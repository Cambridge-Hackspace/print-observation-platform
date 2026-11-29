<script lang="ts">
  // The guides (#74): each, where it stands, and the editor for one.
  import { onMount } from 'svelte';
  import { Button } from '../design';
  import { call } from '../api';
  import type { GuideSummary } from '../generated/GuideSummary';
  import GuideEditor from './GuideEditor.svelte';
  import { standing } from './guideEdit';

  let guides: GuideSummary[] | null = $state(null);
  let problem: string | null = $state(null);
  /** The guide being edited: a slug, 'new', or none. */
  let editing: string | null = $state(null);

  async function load() {
    const a = await call<GuideSummary[]>('GET', '/api/admin/guides');
    if (a.ok) guides = a.data;
    else problem = a.error;
  }
  onMount(load);

  function close() {
    editing = null;
    load();
  }
</script>

<section class="guides" data-testid="guides" aria-labelledby="guides-h">
  <div class="head">
    <h2 id="guides-h">Guides</h2>
    {#if editing === null}<Button size="sm" onclick={() => (editing = 'new')}>Write a guide</Button>{/if}
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if editing !== null}
    {#key editing}
      <GuideEditor slug={editing === 'new' ? null : editing} onclose={close} />
    {/key}
  {:else if guides === null}
    {#if !problem}<p class="muted" role="status">Loading…</p>{/if}
  {:else if guides.length === 0}
    <p class="muted">No guides yet.</p>
  {:else}
    <ul class="list">
      {#each guides as g (g.slug)}
        <li>
          <button type="button" class="open" onclick={() => (editing = g.slug)}>{g.title}</button>
          <span class="muted small" data-testid="standing-{g.slug}">{standing(g)}</span>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .guides {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px 22px;
    background: var(--pop-panel);
    border-radius: var(--pop-radius);
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
  }
  h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 600;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: baseline;
  }
  .open {
    background: none;
    border: none;
    padding: 0;
    font: inherit;
    font-weight: 500;
    color: var(--pop-text);
    text-decoration: underline;
    cursor: pointer;
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 14px;
  }
  p {
    margin: 0;
  }
  .problem {
    padding: 10px 14px;
    background: var(--pop-coral);
    color: var(--pop-ink);
    border-radius: 4px;
  }
</style>
