<script lang="ts">
  // Messages about your own prints (#70), in the You tab. With CS:S, CS:S
  // sends them and you choose there: POP keeps no address. Without, POP
  // emails you itself, once you've confirmed your address from the link it
  // sends, and only the kinds you want.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { sensitive } from '../feedback/sensitive';
  import type { MyMessages } from '../generated/MyMessages';
  import type { PushKey } from '../generated/PushKey';
  import { browser as thisBrowser, state as alertsNow, subscribe, unsubscribe, type AlertsState, type Browser } from './alerts';

  let {
    /** The browser's push, given by tests; this browser's otherwise. */
    browser = thisBrowser(),
  }: { browser?: Browser | null } = $props();

  let mine = $state<MyMessages | null>(null);
  let address = $state('');
  let problem = $state<string | null>(null);
  let sent = $state<string | null>(null);
  let busy = $state(false);
  let input = $state<HTMLInputElement | null>(null);
  /** POP's key for alerts, where it sends them. */
  let pushKey = $state<string | null>(null);
  let alerts = $state<AlertsState>('unsupported');
  /** Whether they've given POP an address: the button's word. */
  const given = $derived(mine?.email != null);

  async function load() {
    const a = await call<MyMessages>('GET', '/api/me/messages');
    if (a.ok) {
      mine = a.data;
      if (a.data.email && address === '') address = a.data.email.address;
    } else problem = a.error;
  }

  onMount(async () => {
    await load();
    const k = await call<PushKey>('GET', '/api/push/key');
    if (!k.ok) return;
    pushKey = k.data.key;
    alerts = await alertsNow(browser).catch(() => 'unsupported' as const);
  });

  async function alertsOn() {
    if (!browser || !pushKey) return;
    busy = true;
    problem = null;
    try {
      const sub = await subscribe(browser, pushKey);
      if (sub === 'blocked') {
        alerts = 'blocked';
        return;
      }
      const a = await call<unknown>('POST', '/api/me/push', sub);
      if (a.ok) alerts = 'on';
      else problem = a.error;
    } catch (e) {
      problem = `This phone couldn’t turn on alerts: ${e instanceof Error ? e.message : String(e)}`;
    } finally {
      busy = false;
    }
  }

  async function alertsOff() {
    if (!browser) return;
    busy = true;
    problem = null;
    try {
      const endpoint = await unsubscribe(browser);
      if (endpoint) {
        const a = await call<unknown>('DELETE', '/api/me/push', { endpoint });
        if (!a.ok) problem = a.error;
      }
      alerts = 'off';
    } catch (e) {
      problem = `This phone couldn’t turn off alerts: ${e instanceof Error ? e.message : String(e)}`;
    } finally {
      busy = false;
    }
  }

  async function give(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    problem = null;
    sent = null;
    // An email box strips the spaces round what's typed; POP does too.
    const to = address;
    const a = await call<unknown>('PUT', '/api/me/messages/email', { address: to });
    busy = false;
    if (!a.ok) {
      problem = a.error;
      return;
    }
    sent = to;
    await load();
  }

  async function forget() {
    busy = true;
    problem = null;
    const a = await call<unknown>('DELETE', '/api/me/messages/email');
    busy = false;
    if (!a.ok) problem = a.error;
    // What was typed goes too: the box shows what it holds, not only what
    // POP last gave it.
    address = '';
    if (input) input.value = '';
    sent = null;
    await load();
  }

  async function want(kind: string, wanted: boolean) {
    problem = null;
    const a = await call<unknown>('PUT', `/api/me/messages/kinds/${encodeURIComponent(kind)}`, { wanted });
    if (!a.ok) problem = a.error;
    await load();
  }
</script>

{#if mine && mine.via !== 'none'}
  <section class="messages" aria-labelledby="messages" data-testid="messages">
    <h2 id="messages">Messages about your prints</h2>
    {#if mine.via === 'relay'}
      <p class="muted">{mine.relay} sends them, when your print is done, needs a hand, or it’s your turn. Choose where and which in {mine.relay}.</p>
    {:else}
      <p class="muted">POP can email you when your print is done, needs a hand, or it’s your turn on a printer.</p>
      {#if mine.email}
        <p data-testid="email-state">
          {#if mine.email.confirmed}
            POP emails <strong use:sensitive={'email'}>{mine.email.address}</strong>.
          {:else}
            Open the link POP sent to <strong use:sensitive={'email'}>{mine.email.address}</strong> to start. Nothing is sent until you do.
          {/if}
        </p>
      {/if}
      {#if sent}<p role="status">Sent a link to <span use:sensitive={'email'}>{sent}</span>.</p>{/if}
      <form class="row" onsubmit={give}>
        <label for="message-email" class="visually-hidden">Your email address</label>
        <input bind:this={input} id="message-email" use:sensitive={'email'} type="email" autocomplete="email" value={address} oninput={(e) => (address = (e.currentTarget as HTMLInputElement).value)} placeholder="you@example.org" required />
        <button type="submit" class="action" disabled={busy || address.trim() === ''}>{given ? 'Change' : 'Email me'}</button>
      </form>
      {#if mine.email}
        <button type="button" class="link" disabled={busy} onclick={forget}>Forget my address</button>
        <fieldset>
          <legend>Email me when</legend>
          {#each mine.kinds as k (k.kind)}
            <label>
              <input id="want-{k.kind}" type="checkbox" checked={k.wanted} onchange={(e) => want(k.kind, (e.currentTarget as HTMLInputElement).checked)} />
              {k.label}
            </label>
          {/each}
        </fieldset>
      {/if}
    {/if}
    {#if pushKey}
      <div class="alerts" data-testid="alerts" data-state={alerts}>
        <h3>Alerts on this phone</h3>
        {#if alerts === 'unsupported'}
          <p class="muted">This browser can’t show alerts. On an iPhone, add POP to your Home Screen first, then open it from there.</p>
        {:else if alerts === 'blocked'}
          <p class="muted">This phone blocks POP’s alerts. Allow them in its settings for this site, then come back.</p>
        {:else if alerts === 'on'}
          <p>This phone shows an alert for each message.</p>
          <button type="button" class="action" disabled={busy} onclick={alertsOff}>Turn off alerts</button>
        {:else}
          <p class="muted">Get an alert on this phone for each message, as well.</p>
          <button type="button" class="action" disabled={busy} onclick={alertsOn}>Turn on alerts</button>
        {/if}
      </div>
    {/if}
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  </section>
{/if}

<style>
  .messages {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 20px;
  }
  .messages h2 {
    margin: 0;
    font-size: 19px;
  }
  .messages p {
    margin: 0;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  input[type='email'] {
    flex: 1 1 14rem;
    min-width: 0;
    font: inherit;
    font-size: 17px;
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
  .link {
    align-self: flex-start;
    font: inherit;
    color: var(--pop-butter);
    background: none;
    border: 0;
    padding: 0;
    text-decoration: underline;
    cursor: pointer;
  }
  .alerts {
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: flex-start;
  }
  .alerts h3 {
    margin: 0;
    font-size: 17px;
  }
  .alerts p {
    margin: 0;
  }
  fieldset {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 10px 12px;
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
  }
  fieldset label {
    display: flex;
    gap: 10px;
    align-items: center;
    min-height: 40px;
  }
  input[type='checkbox'] {
    width: 22px;
    height: 22px;
  }
  .problem {
    color: var(--pop-coral);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>
