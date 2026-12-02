<script lang="ts">
  // Printer models (#24): slicers name the same printer differently, and POP
  // matches a print to the printers it was sliced for by the model its
  // slicer wrote. What POP doesn't join by itself, an admin joins here: the
  // models waiting prints name that no printer on the tower fits are listed
  // first, each with the tower's models to choose from.
  import { onMount } from 'svelte';
  import { Button } from '../design';
  import { call } from '../api';
  import type { ModelAlias } from '../generated/ModelAlias';
  import type { PrinterModels } from '../generated/PrinterModels';

  let models: PrinterModels | null = $state(null);
  let problem: string | null = $state(null);
  /** What was just done, in words: printer models only, never a member's. */
  let confirmed: string | null = $state(null);
  /** The printer model chosen for each unmatched file model, while chosen. */
  let chosen: Record<string, string> = $state({});
  let fileModel = $state('');
  let printerModel = $state('');

  async function load() {
    const a = await call<PrinterModels>('GET', '/api/admin/models');
    if (a.ok) models = a.data;
    else problem = a.error;
  }
  onMount(load);

  async function join(file_model: string, printer_model: string) {
    problem = null;
    confirmed = null;
    const a = await call<ModelAlias>('POST', '/api/admin/model-aliases', { file_model, printer_model });
    if (a.ok) {
      confirmed = `A file sliced for “${a.data.file_model}” now fits the ${a.data.printer_model}.`;
      delete chosen[file_model];
      fileModel = '';
    } else problem = a.error;
    await load();
  }

  async function add(e: SubmitEvent) {
    e.preventDefault();
    await join(fileModel.trim(), printerModel);
  }

  async function remove(a: ModelAlias) {
    problem = null;
    confirmed = null;
    const r = await call('DELETE', `/api/admin/model-aliases/${a.id}`);
    if (r.ok) confirmed = `A file sliced for “${a.file_model}” no longer fits the ${a.printer_model}, unless it is one.`;
    else problem = r.error;
    await load();
  }
</script>

<section class="models" data-testid="models" aria-labelledby="models-h">
  <div class="head">
    <h2 id="models-h">Printer models</h2>
    <span class="muted">A print is offered the printers it was sliced for, by the model its slicer wrote.</span>
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if confirmed}<p class="confirmed" role="status">{confirmed}</p>{/if}
  {#if models === null}
    <p class="muted" role="status">Loading…</p>
  {:else}
    {#if models.unmatched.length > 0}
      <h3>Sliced for a model no printer is</h3>
      <ul>
        {#each models.unmatched as u (u.file_model)}
          <li data-testid="unmatched">
            <span class="model">{u.file_model}</span>
            <span class="muted">{u.prints} waiting {u.prints === 1 ? 'print' : 'prints'}</span>
            {#if models.printers.length > 0}
              <span class="row">
                <label for="join-{u.file_model}" class="muted">Is a</label>
                <select
                  id="join-{u.file_model}"
                  value={chosen[u.file_model] ?? ''}
                  onchange={(e) => (chosen[u.file_model] = e.currentTarget.value)}
                >
                  <option value="" disabled>printer model…</option>
                  {#each models.printers as m (m)}<option value={m}>{m}</option>{/each}
                </select>
                <Button
                  size="sm"
                  disabled={!chosen[u.file_model]}
                  onclick={() => join(u.file_model, chosen[u.file_model]!)}
                  aria-label="Join {u.file_model} to the chosen model">Join</Button
                >
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}

    <h3>Aliases</h3>
    {#if models.aliases.length === 0}
      <p class="muted">None. POP matches a model however it is spelled, and with or without its maker’s name: an alias is for the rest.</p>
    {:else}
      <ul>
        {#each models.aliases as a (a.id)}
          <li data-testid="alias">
            <span><span class="model">{a.file_model}</span> <span class="muted">fits the</span> <span class="model">{a.printer_model}</span></span>
            <Button size="sm" onclick={() => remove(a)} aria-label="Remove the alias of {a.file_model} for {a.printer_model}">Remove</Button>
          </li>
        {/each}
      </ul>
    {/if}

    {#if models.printers.length > 0}
      <form class="add" onsubmit={add}>
        <span class="row">
          <label for="alias-file">A file sliced for</label>
          <input id="alias-file" bind:value={fileModel} maxlength="128" placeholder="ENDER3V2" required />
          <label for="alias-printer">fits the</label>
          <select id="alias-printer" bind:value={printerModel} required>
            <option value="" disabled>printer model…</option>
            {#each models.printers as m (m)}<option value={m}>{m}</option>{/each}
          </select>
          <Button size="sm" type="submit" disabled={fileModel.trim() === '' || printerModel === ''}>Add the alias</Button>
        </span>
      </form>
    {:else}
      <p class="muted">No printer on the tower has a model in BAM! yet, so there is nothing to join a model to.</p>
    {/if}
  {/if}
</section>

<style>
  .models {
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
    flex-wrap: wrap;
    gap: 8px;
    font-size: 14px;
  }
  h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 600;
  }
  h3 {
    margin: 4px 0 0;
    font-size: 17px;
    font-weight: 600;
  }
  .muted {
    color: var(--pop-muted);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  li {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 14px;
  }
  .model {
    font-weight: 500;
  }
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  li .row {
    margin-left: auto;
  }
  label {
    font-size: 14px;
  }
  input,
  select {
    font: inherit;
    font-size: 16px;
    padding: 8px 10px;
    color: var(--pop-text);
    background: var(--pop-panel);
    border: 2px solid var(--pop-line);
    border-radius: 4px;
  }
  input:focus-visible,
  select:focus-visible {
    outline: 3px solid var(--pop-cream);
    outline-offset: 2px;
  }
  .problem {
    margin: 0;
    padding: 10px 14px;
    background: var(--pop-coral);
    color: var(--pop-ink);
    border-radius: 4px;
  }
  .confirmed {
    margin: 0;
  }
</style>
