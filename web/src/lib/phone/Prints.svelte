<script lang="ts">
  // Your prints (#41): send a sliced file from the browser, see what POP read
  // from it, and the prints waiting for you at the tower. A print starts only
  // when you tap in at the tower (#45); this sends it there.
  import { onMount } from 'svelte';
  import { call, sendFile } from '../api';
  import { ago } from '../admin/kiosks';
  import { sensitive } from '../feedback/sensitive';
  import type { Print } from '../generated/Print';
  import { ACCEPT, facts, ordered, waits } from './waiting';

  let prints = $state<Print[] | null>(null);
  let file = $state<File | null>(null);
  let input: HTMLInputElement | undefined = $state();
  let sent = $state<Print | null>(null);
  let problem = $state<string | null>(null);
  let busy = $state(false);
  let sending = $state(false);
  /** The print asked to be deleted, waiting to be confirmed. */
  let deleting = $state<string | null>(null);
  let now = $state(Date.now());

  const listed = $derived(ordered(prints ?? []));

  async function load() {
    const a = await call<Print[]>('GET', '/api/prints');
    now = Date.now();
    if (a.ok) prints = a.data;
    else problem = a.error;
  }

  onMount(load);

  async function send(e: SubmitEvent) {
    e.preventDefault();
    if (!file) return;
    busy = sending = true;
    problem = null;
    sent = null;
    const a = await sendFile<Print>('/api/prints', file);
    busy = sending = false;
    if (!a.ok) {
      problem = a.error;
      return;
    }
    sent = a.data;
    file = null;
    if (input) input.value = '';
    await load();
  }

  async function remove(id: string) {
    busy = true;
    problem = null;
    const a = await call<unknown>('DELETE', `/api/prints/${encodeURIComponent(id)}`);
    busy = false;
    deleting = null;
    if (!a.ok) problem = a.error;
    if (sent?.id === id) sent = null;
    await load();
  }

  /** Tell me when it's done (#62): asked, or not, for one print. */
  async function tellMe(p: Print, on: boolean) {
    problem = null;
    const a = await call<unknown>('PUT', `/api/prints/${encodeURIComponent(p.id)}/tell-me`, { on });
    if (!a.ok) problem = a.error;
    await load();
  }

  const thumb = (p: Print, plate: number) => `/api/prints/${encodeURIComponent(p.id)}/plates/${plate}/thumbnail`;
</script>

{#snippet plates(p: Print)}
  {#each p.plates as plate (plate.index)}
    <div class="plate">
      {#if plate.has_thumbnail}
        <img src={thumb(p, plate.index)} alt="Plate {plate.index} of {p.filename}, as the slicer drew it" width="72" height="72" />
      {/if}
      <div>
        {#if p.plates.length > 1}<span class="pl">Plate {plate.index}</span>{/if}
        {#if facts(plate).length > 0}
          <ul class="facts">
            {#each facts(plate) as f}<li>{f}</li>{/each}
          </ul>
        {:else}
          <span class="muted">The slicer wrote nothing POP reads into this one.</span>
        {/if}
        {#if plate.filaments.some((f) => f.color)}
          <span class="swatches" aria-hidden="true">
            {#each plate.filaments as f (f.slot)}
              {#if f.color}<span class="swatch" style:background={f.color.slice(0, 7)}></span>{/if}
            {/each}
          </span>
        {/if}
      </div>
    </div>
  {/each}
{/snippet}

<section class="prints" aria-labelledby="send" data-testid="prints">
  <h2 id="send">Send a print</h2>
  <p class="muted">
    Choose a file you’ve sliced: G-code, binary G-code from PrusaSlicer, or a .gcode.3mf from OrcaSlicer or Bambu Studio. It waits here until you tap in at the
    tower to start it.
  </p>
  <form class="row" onsubmit={send}>
    <label for="print-file" class="visually-hidden">The sliced file</label>
    <input
      id="print-file"
      type="file"
      accept={ACCEPT}
      bind:this={input}
      onchange={(e) => {
        file = (e.currentTarget as HTMLInputElement).files?.[0] ?? null;
        sent = null;
        problem = null;
      }}
    />
    <button type="submit" class="action" disabled={busy || file === null}>{sending ? 'Sending…' : 'Send to the tower'}</button>
  </form>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}

  {#if sent}
    <div class="sent" role="status" data-testid="sent">
      <p><strong use:sensitive={'file'}>{sent.filename}</strong> is waiting for you. Tap in at the tower to start it.</p>
      {@render plates(sent)}
    </div>
  {/if}

  <h2 id="waiting">Waiting for you</h2>
  {#if prints === null}
    <p class="muted" role="status">Loading…</p>
  {:else if listed.length === 0}
    <p class="muted">Nothing is waiting. A print you send here or from your slicer shows up here.</p>
  {:else}
    <ul class="list" aria-labelledby="waiting">
      {#each listed as p (p.id)}
        <li data-testid="print" data-expired={p.expired_at !== null}>
          <span class="pname" use:sensitive={'file'}>{p.filename}</span>
          {#if p.expired_at !== null}
            <span class="muted">Not sent in time, so POP deleted it {ago(p.expired_at, now)}.</span>
            <button type="button" class="link" disabled={busy} onclick={() => remove(p.id)}>Dismiss</button>
          {:else}
            <span class="muted small">Uploaded {ago(p.created_at, now)} · {waits(p, now)}</span>
            {@render plates(p)}
            {#if p.tell_me !== null}
              <label class="tell">
                <input
                  type="checkbox"
                  id="tell-{p.id}"
                  checked={p.tell_me}
                  onchange={(e) => tellMe(p, e.currentTarget.checked)}
                />
                <span>Tell me when it’s done or needs a hand <span class="muted small">(as you chose in CS:S)</span></span>
              </label>
            {/if}
            {#if deleting === p.id}
              <span class="row">
                <button type="button" class="action danger" disabled={busy} onclick={() => remove(p.id)}>Delete it</button>
                <button type="button" class="action" onclick={() => (deleting = null)}>Keep it</button>
              </span>
            {:else}
              <button type="button" class="link" aria-label="Delete {p.filename}" onclick={() => (deleting = p.id)}>Delete</button>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .prints {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .prints h2 {
    margin: 8px 0 0;
    font-size: 19px;
  }
  .tell {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 15px;
  }
  .tell input {
    width: 20px;
    height: 20px;
    margin: 0;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  input[type='file'] {
    flex: 1 1 14rem;
    min-width: 0;
    font: inherit;
    font-size: 16px;
    padding: 10px;
    color: var(--pop-text);
    background: var(--pop-ground);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
  }
  .action {
    font: inherit;
    font-size: 17px;
    font-weight: 500;
    height: 48px;
    padding: 0 20px;
    color: var(--pop-text);
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .action:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .danger {
    color: var(--pop-ink);
    background: var(--pop-coral);
    border-color: var(--pop-ink);
  }
  .link {
    font: inherit;
    color: var(--pop-butter);
    background: none;
    border: 0;
    padding: 0;
    text-decoration: underline;
    cursor: pointer;
    justify-self: start;
  }
  .sent {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px;
    background: var(--pop-panel);
    border: 3px solid var(--pop-sage);
    border-radius: var(--pop-radius);
  }
  .sent p {
    margin: 0;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .list li {
    display: grid;
    gap: 6px;
    padding: 12px 14px;
    background: var(--pop-panel);
    border-radius: var(--pop-radius);
  }
  .pname {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .plate {
    display: flex;
    gap: 12px;
    align-items: flex-start;
  }
  .plate img {
    flex: none;
    width: 72px;
    height: 72px;
    object-fit: contain;
    background: var(--pop-ground);
    border-radius: 4px;
  }
  .pl {
    font-weight: 500;
  }
  .facts {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 2px 12px;
    font-size: 15px;
  }
  .swatches {
    display: flex;
    gap: 4px;
    margin-top: 6px;
  }
  .swatch {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid var(--pop-ink);
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 14px;
  }
  .problem {
    margin: 0;
    color: var(--pop-coral);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  button:focus-visible,
  input:focus-visible {
    outline: 3px solid var(--pop-cream);
    outline-offset: 2px;
  }
</style>
