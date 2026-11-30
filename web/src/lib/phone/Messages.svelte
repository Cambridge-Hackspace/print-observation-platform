<script lang="ts">
  // Messages about your own prints (#70), in the You tab. With CS:S, CS:S
  // sends them and you choose there: POP keeps no address. Without, POP
  // emails you itself, once you've confirmed your address from the link it
  // sends, and only the kinds you want.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import { sensitive } from '../feedback/sensitive';
  import type { MyMessages } from '../generated/MyMessages';

  let mine = $state<MyMessages | null>(null);
  let address = $state('');
  let problem = $state<string | null>(null);
  let sent = $state<string | null>(null);
  let busy = $state(false);
  let input = $state<HTMLInputElement | null>(null);
  /** Whether they've given POP an address: the button's word. */
  const given = $derived(mine?.email != null);

  async function load() {
    const a = await call<MyMessages>('GET', '/api/me/messages');
    if (a.ok) {
      mine = a.data;
      if (a.data.email && address === '') address = a.data.email.address;
    } else problem = a.error;
  }

  onMount(load);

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
