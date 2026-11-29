<script lang="ts">
  // Settings (#89): the kiosk's timings and who may clear a bed, set here
  // over the configuration file's, and what each adapter is. The checks
  // have their own section; sign-in providers and the group chat theirs.
  import { onMount } from 'svelte';
  import { Button } from '../design';
  import { call } from '../api';
  import type { AdminSettings } from '../generated/AdminSettings';

  let settings: AdminSettings | null = $state(null);
  let problem: string | null = $state(null);
  let confirmed: string | null = $state(null);
  let idle = $state('');
  let hold = $state('');
  let bed = $state('');

  async function load() {
    const a = await call<AdminSettings>('GET', '/api/admin/settings');
    if (!a.ok) {
      problem = a.error;
      return;
    }
    settings = a.data;
    idle = a.data.idle_secs.value;
    hold = a.data.turn_hold_secs.value;
    bed = a.data.bed_cleared_by.value;
  }
  onMount(load);

  async function put(key: string, value: string | null, done: string) {
    problem = null;
    confirmed = null;
    const a = await call('PUT', `/api/admin/settings/${key}`, { value });
    if (a.ok) confirmed = done;
    else problem = a.error;
    await load();
  }

  const yes = (b: boolean) => (b ? 'set up' : 'not set up');
</script>

{#snippet row(id: string, label: string, hint: string, key: string, onDesk: boolean, input: import('svelte').Snippet, value: () => string)}
  <div class="row" data-testid="setting-{key}">
    <label for={id}><span class="name">{label}</span><span class="muted small">{hint}</span></label>
    {@render input()}
    <Button size="sm" onclick={() => put(key, value(), `${label}: ${value()}.`)}>Save</Button>
    {#if onDesk}
      <Button size="sm" onclick={() => put(key, null, `${label}: as the configuration file says.`)}>Use the file’s</Button>
    {:else}
      <span class="muted small">From the configuration file</span>
    {/if}
  </div>
{/snippet}

<section class="settings" data-testid="settings" aria-labelledby="settings-h">
  <div class="head">
    <h2 id="settings-h">Settings</h2>
    <span class="muted">Set here, they win over the configuration file’s, at once.</span>
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if confirmed}<p role="status">{confirmed}</p>{/if}
  {#if settings}
    {#snippet idleInput()}<input id="set-idle" type="number" min="15" max="3600" bind:value={idle} />{/snippet}
    {#snippet holdInput()}<input id="set-hold" type="number" min="60" max="3600" bind:value={hold} />{/snippet}
    {#snippet bedInput()}
      <select id="set-bed" bind:value={bed}>
        <option value="member">Any member</option>
        <option value="admin">Only an admin</option>
      </select>
    {/snippet}
    {@render row('set-idle', 'Kiosk session', 'Seconds a session lasts with the screen left alone, 15 to 3600', 'kiosk.idle_secs', settings.idle_secs.on_desk, idleInput, () => String(idle))}
    {@render row('set-hold', 'Line hold', 'Seconds a free printer is held for the first in its line, 60 to 3600', 'kiosk.turn_hold_secs', settings.turn_hold_secs.on_desk, holdInput, () => String(hold))}
    {@render row('set-bed', 'Clearing a bed', 'Who may say a bed is cleared at the kiosk', 'kiosk.bed_cleared_by', settings.bed_cleared_by.on_desk, bedInput, () => bed)}
    <h3>Adapters</h3>
    <dl data-testid="adapters">
      <dt>Printers (BAM!)</dt><dd>{yes(settings.adapters.bam)}</dd>
      <dt>Cameras (go2rtc)</dt><dd>{yes(settings.adapters.go2rtc)}</dd>
      <dt>Sign-in</dt><dd>{settings.adapters.sign_in.length ? settings.adapters.sign_in.join(', ') : 'POP’s own accounts only'}</dd>
      <dt>Cards (CS:S)</dt><dd>{yes(settings.adapters.cards)}</dd>
      <dt>Training</dt><dd>{settings.adapters.training === 'css' ? 'from CS:S' : 'ticked on this desk'}</dd>
      <dt>Group chat</dt><dd>{yes(settings.adapters.group_chat)}</dd>
      <dt>Feedback</dt><dd>{yes(settings.adapters.feedback)}</dd>
      <dt>Messages to members</dt><dd>{settings.adapters.messages ? `through ${settings.adapters.messages}` : 'not set up'}</dd>
    </dl>
    <p class="muted small">Adapters are set in the configuration file, and the group chat in its own section here (docs/deployment.md).</p>
  {:else if !problem}
    <p class="muted" role="status">Loading…</p>
  {/if}
</section>

<style>
  .settings {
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
    margin: 8px 0 0;
    font-size: 17px;
  }
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
  }
  label {
    flex: 1 1 18rem;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .name {
    font-weight: 500;
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 14px;
  }
  input,
  select {
    font: inherit;
    font-size: 16px;
    padding: 8px 10px;
    width: 9rem;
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
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 16px;
    margin: 0;
  }
  dd {
    margin: 0;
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
