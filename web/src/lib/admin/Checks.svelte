<script lang="ts">
  // The checks that can stop a print (#43): each off, warn or block,
  // tower-wide, and for a printer where an admin says otherwise. A warning
  // lets the member carry on, and POP records that they did.
  import { onMount } from 'svelte';
  import { Button } from '../design';
  import { call } from '../api';
  import type { AdminPrinter } from '../generated/AdminPrinter';
  import type { CheckKind } from '../generated/CheckKind';
  import type { CheckMode } from '../generated/CheckMode';
  import type { CheckSettings } from '../generated/CheckSettings';

  let { printers }: { printers: AdminPrinter[] } = $props();

  let settings: CheckSettings | null = $state(null);
  let problem: string | null = $state(null);
  let confirmed: string | null = $state(null);
  let printer = $state('');
  let check: CheckKind | '' = $state('');
  let mode: CheckMode | '' = $state('');

  const NAMES: Record<CheckKind, string> = {
    training: 'Training',
    bed_cleared: 'Bed cleared',
    model: 'Printer model',
    material: 'Material',
    filament: 'Filament',
  };
  const ASKS: Record<CheckKind, string> = {
    training: 'Is the member trained on the printer?',
    bed_cleared: 'Is the last print off the bed?',
    model: 'Was the file sliced for this printer?',
    material: 'Does the printer take the print’s filament?',
    filament: 'Does the shelf have enough of the print’s filament?',
  };
  const MODES: { mode: CheckMode; says: string }[] = [
    { mode: 'off', says: 'Off' },
    { mode: 'warn', says: 'Warn' },
    { mode: 'block', says: 'Block' },
  ];
  const nameOf = (id: string) => printers.find((p) => p.bam_id === id)?.name ?? id;
  const onTower = $derived(printers.filter((p) => p.tower === 'added'));

  async function load() {
    const a = await call<CheckSettings>('GET', '/api/admin/checks');
    if (a.ok) settings = a.data;
    else problem = a.error;
  }
  onMount(load);

  async function put(url: string, to: CheckMode | null, done: string) {
    problem = null;
    confirmed = null;
    const a = await call('PUT', url, { mode: to });
    if (a.ok) confirmed = done;
    else problem = a.error;
    await load();
  }

  const setTower = (k: CheckKind, to: CheckMode) =>
    put(`/api/admin/checks/${k}`, to, `${NAMES[k]} is now ${to} on every printer that doesn’t say otherwise.`);

  const setPrinter = (id: string, k: CheckKind, to: CheckMode | null) =>
    put(
      `/api/admin/printers/${encodeURIComponent(id)}/checks/${k}`,
      to,
      to === null ? `${nameOf(id)} now does as the tower does for ${NAMES[k].toLowerCase()}.` : `${NAMES[k]} is now ${to} on ${nameOf(id)}.`,
    );

  async function add(e: SubmitEvent) {
    e.preventDefault();
    if (!printer || !check || !mode) return;
    await setPrinter(printer, check, mode);
    printer = check = mode = '';
  }
</script>

<section class="checks" data-testid="checks" aria-labelledby="checks-h">
  <div class="head">
    <h2 id="checks-h">Checks</h2>
    <span class="muted">What POP asks before a print is sent. A warning lets the member carry on, and is recorded.</span>
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if confirmed}<p class="said" role="status">{confirmed}</p>{/if}
  {#if settings === null}
    <p class="muted" role="status">Loading…</p>
  {:else}
    <table>
      <thead><tr><th scope="col">Check</th><th scope="col">On every printer</th></tr></thead>
      <tbody>
        {#each settings.tower as s (s.check)}
          <tr data-testid="check">
            <th scope="row"><span class="cname">{NAMES[s.check]}</span><span class="muted small">{ASKS[s.check]}</span></th>
            <td>
              <span class="modes" role="radiogroup" aria-label="{NAMES[s.check]}, on every printer">
                {#each MODES as m (m.mode)}
                  <button
                    type="button"
                    role="radio"
                    aria-checked={s.mode === m.mode}
                    class:on={s.mode === m.mode}
                    onclick={() => s.mode !== m.mode && setTower(s.check, m.mode)}>{m.says}</button
                  >
                {/each}
              </span>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>

    <h3>Printers that do otherwise</h3>
    {#if settings.overrides.length === 0}
      <p class="muted">None: every printer does as above.</p>
    {:else}
      <ul>
        {#each settings.overrides as o (o.printer + o.check)}
          <li data-testid="override">
            <span><strong>{nameOf(o.printer)}</strong>: {NAMES[o.check].toLowerCase()} is <strong>{o.mode}</strong></span>
            <Button size="sm" onclick={() => setPrinter(o.printer, o.check, null)} aria-label="Make {nameOf(o.printer)} do as the tower does for {NAMES[o.check].toLowerCase()}"
              >As the tower</Button
            >
          </li>
        {/each}
      </ul>
    {/if}
    {#if onTower.length > 0}
      <form class="row" onsubmit={add}>
        <label for="override-printer">On</label>
        <select id="override-printer" bind:value={printer} required>
          <option value="" disabled>printer…</option>
          {#each onTower as p (p.bam_id)}<option value={p.bam_id}>{p.name}</option>{/each}
        </select>
        <label for="override-check">the check</label>
        <select id="override-check" bind:value={check} required>
          <option value="" disabled>check…</option>
          {#each settings.tower as s (s.check)}<option value={s.check}>{NAMES[s.check]}</option>{/each}
        </select>
        <label for="override-mode">is</label>
        <select id="override-mode" bind:value={mode} required>
          <option value="" disabled>…</option>
          {#each MODES as m (m.mode)}<option value={m.mode}>{m.says.toLowerCase()}</option>{/each}
        </select>
        <Button size="sm" type="submit" disabled={!printer || !check || !mode}>Set it</Button>
      </form>
    {/if}
  {/if}
</section>

<style>
  .checks {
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
  .small {
    font-size: 14px;
    font-weight: 400;
  }
  table {
    border-collapse: collapse;
    width: 100%;
  }
  th,
  td {
    text-align: left;
    padding: 8px 0;
    vertical-align: middle;
  }
  thead th {
    font-size: 14px;
    font-weight: 500;
    color: var(--pop-muted);
  }
  tbody th {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-weight: 400;
  }
  .cname {
    font-weight: 500;
  }
  .modes {
    display: inline-flex;
    border: 2px solid var(--pop-line);
    border-radius: 4px;
    overflow: hidden;
  }
  .modes button {
    font: inherit;
    font-size: 15px;
    padding: 6px 14px;
    color: var(--pop-text);
    background: var(--pop-panel);
    border: 0;
    cursor: pointer;
  }
  .modes button + button {
    border-left: 2px solid var(--pop-line);
  }
  .modes button.on {
    color: var(--pop-ink);
    background: var(--pop-butter);
    font-weight: 600;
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
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  label {
    font-size: 14px;
  }
  select {
    font: inherit;
    font-size: 16px;
    padding: 8px 10px;
    color: var(--pop-text);
    background: var(--pop-panel);
    border: 2px solid var(--pop-line);
    border-radius: 4px;
  }
  select:focus-visible,
  .modes button:focus-visible {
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
  .said {
    margin: 0;
  }
</style>
