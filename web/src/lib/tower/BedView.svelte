<script lang="ts">
  // "Is the bed clear?" (#47), at the kiosk: what POP thinks is on a
  // printer's bed (#36), and "I've cleared the bed" for whoever takes it off,
  // signed in. Who may say so is the tower's setting; POP says if it is not
  // them.
  import { sensitive } from '../feedback/sensitive';
  import { onDestroy, onMount } from 'svelte';
  import { call } from '../api';
  import { Button, Icon, PrinterDrawing } from '../design';
  import type { SessionInfo } from '../generated/SessionInfo';
  import type { TowerPrinter } from '../generated/TowerPrinter';
  import { firstName, jobName } from './need';

  let {
    printer,
    session,
    onback,
    onsignin,
    idleMs = 120_000,
  }: {
    /** As the live stream has it now; undefined once the tower drops it. */
    printer: TowerPrinter | undefined;
    /** Who is signed in here, if anyone. */
    session: SessionInfo | null;
    onback: () => void;
    /** Ask whoever is here to sign in. */
    onsignin: () => void;
    idleMs?: number;
  } = $props();

  let busy = $state(false);
  let problem: string | null = $state(null);
  let cleared = $state(false);

  const onBed = $derived(printer?.on_bed ?? null);
  const what = $derived.by(() => {
    const job = onBed?.job;
    if (!job) return 'The last print';
    const who = firstName(job.owner);
    return who ? `${who}’s ${jobName(job.name)}` : jobName(job.name);
  });

  async function clear() {
    if (!printer) return;
    busy = true;
    problem = null;
    const a = await call('POST', `/api/printers/${encodeURIComponent(printer.id)}/bed-cleared`);
    busy = false;
    if (a.ok) cleared = true;
    else problem = a.error;
  }

  let idle: ReturnType<typeof setTimeout> | undefined;
  const touched = () => {
    clearTimeout(idle);
    idle = setTimeout(onback, idleMs);
  };
  onMount(() => {
    touched();
    for (const e of ['pointerdown', 'keydown', 'wheel', 'touchstart'] as const) {
      window.addEventListener(e, touched, { passive: true });
    }
  });
  onDestroy(() => {
    clearTimeout(idle);
    for (const e of ['pointerdown', 'keydown', 'wheel', 'touchstart'] as const) {
      window.removeEventListener(e, touched);
    }
  });
</script>

<div class="bed" data-testid="bed">
  <header>
    <Button variant="secondary" aria-label="Back to the printers" onclick={onback}>
      <Icon name="back" size={30} />
    </Button>
    <h1>
      {#if !printer}
        That printer has left the tower
      {:else if cleared || !onBed}
        {printer.name}’s bed is clear
      {:else}
        {printer.name}: is the bed clear?
      {/if}
    </h1>
  </header>

  {#if printer && onBed && !cleared}
    <section class="panel">
      <div class="drawing">
        <PrinterDrawing kind="open" body="var(--pop-butter)" nozzle="var(--pop-sage)" size={200} part label="{printer.name}, with a print on its bed" />
      </div>
      <div class="what">
        <p class="words"><span use:sensitive={'file'}>{what}</span> is still on the bed.</p>
        <ol class="steps">
          <li><span class="n" aria-hidden="true">1</span><span>Take the print off, and anything left of it.</span></li>
          <li><span class="n" aria-hidden="true">2</span><span>Check the bed is clean and nothing is on it.</span></li>
          <li><span class="n" aria-hidden="true">3</span><span>Then say so here, and the {printer.name} is free for the next print.</span></li>
        </ol>
        {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
        <div class="actions">
          {#if session}
            <Button variant="primary" disabled={busy} onclick={clear}>I’ve cleared the bed</Button>
          {:else}
            <Button variant="primary" onclick={onsignin}>Sign in to say it’s clear</Button>
          {/if}
        </div>
      </div>
    </section>
  {:else}
    <div class="done" role="status">
      {#if printer && cleared}<p>Thanks. The {printer.name} is free for the next print.</p>{/if}
      <Button variant="primary" onclick={onback}>Back to the printers</Button>
    </div>
  {/if}
</div>

<style>
  .bed {
    box-sizing: border-box;
    height: 100vh;
    display: flex;
    flex-direction: column;
    gap: 24px;
    padding: 28px 56px 32px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: 18px;
  }
  h1 {
    margin: 0;
    font-size: 32px;
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .panel {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    gap: 32px;
    padding: 30px;
    background: var(--pop-panel);
    border-radius: var(--pop-radius);
  }
  .drawing {
    flex: none;
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 20px;
    font-size: 22px;
  }
  .words {
    font-size: 28px;
    font-weight: 600;
  }
  .steps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .steps li {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .n {
    flex: none;
    width: 40px;
    height: 40px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--pop-butter);
    color: var(--pop-ink);
    font-weight: 600;
  }
  .problem {
    padding: 12px 16px;
    background: var(--pop-coral);
    color: var(--pop-ink);
    border-radius: 4px;
  }
  .done {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 20px;
    font-size: 22px;
  }
</style>
