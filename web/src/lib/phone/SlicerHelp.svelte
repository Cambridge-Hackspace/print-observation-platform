<script lang="ts">
  // Adding POP to your slicer, step by step (#42): POP answers as OctoPrint
  // does (#37), so a slicer adds it as a physical printer of that type, with
  // POP's address and one of your keys (#13).
  import { SLICERS, type Shot, type Slicer } from './slicers';

  let {
    /** Where a slicer reaches POP: its public address, or this page's. */
    address,
  }: { address: string } = $props();

  let chosen = $state<Slicer['id']>('orca');
  let copied = $state(false);
  let problem = $state<string | null>(null);
  const slicer = $derived(SLICERS.find((s) => s.id === chosen)!);

  async function copy() {
    problem = null;
    try {
      await navigator.clipboard.writeText(address);
      copied = true;
    } catch {
      problem = 'Couldn’t copy it: select the address and copy it by hand.';
    }
  }
</script>

<section class="help" aria-labelledby="slicer-help" data-testid="slicer-help">
  <h2 id="slicer-help">Add POP to your slicer</h2>
  <p class="muted">Do this once for each slicer. After that, a print you send waits for you here: tap in at the tower to start it.</p>

  <div class="address">
    <span class="muted">POP’s address</span>
    <code data-testid="address">{address}</code>
    <button type="button" class="action" onclick={copy}>{copied ? 'Copied' : 'Copy'}</button>
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}

  <fieldset class="pick">
    <legend class="visually-hidden">Your slicer</legend>
    {#each SLICERS as s (s.id)}
      <label class:on={chosen === s.id}>
        <input id="slicer-{s.id}" type="radio" name="slicer" value={s.id} bind:group={chosen} />
        {s.name}
      </label>
    {/each}
  </fieldset>

  {#snippet shots(list: Shot[])}
    {#each list as s (s.src)}
      <img class="shot" src={s.src} alt={s.alt} width={s.width} height={s.height} loading="lazy" />
    {/each}
  {/snippet}
  <ol class="steps" data-testid="steps">
    <li>Make a key above, named for this slicer, and copy it.</li>
    <li>{slicer.open}{@render shots(slicer.shots.open)}</li>
    <li>
      Set <strong>{slicer.hostTypeField}</strong> to <strong>{slicer.hostType}</strong>.{#if slicer.hostTypeStarts}{' '}It starts
        as {slicer.hostTypeStarts}.{/if}
    </li>
    <li>In <strong>{slicer.addressField}</strong>, enter <code>{address}</code>.</li>
    <li>In <strong>{slicer.keyField}</strong>, paste your key.{@render shots(slicer.shots.fields)}</li>
    <li>Click <strong>Test</strong>. When it says it connected, click <strong>OK</strong>.{@render shots(slicer.shots.test)}</li>
    <li>{slicer.send}{@render shots(slicer.shots.send)}</li>
  </ol>
  <p class="muted">{slicer.note}</p>
</section>

<style>
  .help {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 20px;
  }
  .help h2 {
    margin: 0;
    font-size: 19px;
  }
  .help p {
    margin: 0;
  }
  .address {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  code {
    font-family: ui-monospace, 'SFMono-Regular', Menlo, monospace;
    overflow-wrap: anywhere;
  }
  .address code {
    flex: 1 1 12rem;
    padding: 8px;
    background: var(--pop-ground);
    border-radius: 4px;
    user-select: all;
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
  .pick {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  .pick label {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 48px;
    padding: 0 16px;
    background: var(--pop-panel);
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
    cursor: pointer;
  }
  .pick label.on {
    border-color: var(--pop-butter);
  }
  .pick label:focus-within {
    outline: 2px solid var(--pop-butter);
    outline-offset: 2px;
  }
  .shot {
    display: block;
    max-width: 100%;
    height: auto;
    margin-top: 8px;
    border: 2px solid var(--pop-line);
    border-radius: var(--pop-radius);
  }
  .steps {
    margin: 0;
    padding-left: 1.5em;
    display: flex;
    flex-direction: column;
    gap: 8px;
    line-height: 1.45;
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
