<script lang="ts">
  // "Where should it print?" (#53, round 6): every printer for the chosen
  // print, each with its state and, where it can't be used, why. Free
  // printers the checks pass come first; one that warns says so, and printing
  // there anyway is the member's to say (#43, recorded). A busy one can be
  // waited for (#46); a finished one's bed cleared (#47); one that needs a
  // hand opened (#55). Where POP reads filament, sending asks which spool
  // is on the printer, and takes what the print uses from it (#78).
  import { sensitive } from '../feedback/sensitive';
  import { call } from '../api';
  import { Button, Icon, PrinterDrawing, StatusSquare } from '../design';
  import type { CheckVerdict } from '../generated/CheckVerdict';
  import type { Print } from '../generated/Print';
  import type { TowerPrinter } from '../generated/TowerPrinter';
  import { card, jobName, need, type Need } from './need';
  import SpoolPicker from './SpoolPicker.svelte';
  import NotEnough from './NotEnough.svelte';
  import type { FilamentShort } from '../generated/FilamentShort';

  let {
    print,
    printers,
    now,
    onback,
    onsent,
    onbed,
    onhand,
    filament = false,
  }: {
    print: Print;
    /** Every printer, as the live stream has them. */
    printers: TowerPrinter[];
    now: Date;
    onback: () => void;
    /** Sent and started: back to the member's screen. */
    onsent: () => void;
    onbed: (id: string) => void;
    onhand: (id: string) => void;
    /** Whether POP reads filament from BAM!, so a send names its spool. */
    filament?: boolean;
  } = $props();

  /** The printer a spool is being chosen for, and whether past warnings. */
  let picking: { printer: TowerPrinter; carryOn: boolean } | null = $state(null);
  /** A spool too light for the print (#54): where, and what is short. */
  let shortOf: { printer: TowerPrinter; carryOn: boolean; short: FilamentShort } | null = $state(null);
  const materials = $derived([
    ...new Set((print.plates[0]?.filaments ?? []).map((f) => f.material?.trim()).filter((m): m is string => !!m)),
  ]);

  let verdicts: Record<string, CheckVerdict | null> = $state({});
  let busyWith: string | null = $state(null);
  let said: Record<string, string> = $state({});
  /** The printer whose warnings are being read, before printing anyway. */
  let warning: string | null = $state(null);

  // The checks for each printer, asked again as printers change state.
  $effect(() => {
    const ids = printers.map((p) => `${p.id}:${p.state.status}:${p.on_bed ? 1 : 0}`);
    void ids;
    let gone = false;
    for (const p of printers) {
      (async () => {
        const a = await call<CheckVerdict>('GET', `/api/prints/${encodeURIComponent(print.id)}/printers/${encodeURIComponent(p.id)}/checks`);
        if (!gone) verdicts[p.id] = a.ok ? a.data : null;
      })();
    }
    return () => {
      gone = true;
    };
  });

  type Kind = 'go' | 'warn' | 'wait' | 'bed' | 'hand' | 'blocked' | 'offline';
  const RANK: Kind[] = ['go', 'warn', 'wait', 'bed', 'hand', 'blocked', 'offline'];
  function kind(p: TowerPrinter): Kind {
    const n: Need = need(p);
    const v = verdicts[p.id];
    if (n === 'offline') return 'offline';
    if (n === 'needs_hand') return 'hand';
    if (n === 'done') return 'bed';
    if (n === 'printing') return 'wait';
    if (v?.blocked) return 'blocked';
    if (v?.warned) return 'warn';
    return 'go';
  }
  const ordered = $derived([...printers].sort((a, b) => RANK.indexOf(kind(a)) - RANK.indexOf(kind(b)) || a.name.localeCompare(b.name)));
  const failing = (p: TowerPrinter, mode: 'block' | 'warn') =>
    (verdicts[p.id]?.results ?? []).filter((r) => !r.passed && r.mode === mode).map((r) => r.reason);

  const COLOR: Record<Kind, string> = {
    go: 'var(--pop-text)',
    warn: 'var(--pop-butter)',
    wait: 'var(--pop-sage)',
    bed: 'var(--pop-butter)',
    hand: 'var(--pop-coral)',
    blocked: 'var(--pop-dim)',
    offline: 'var(--pop-dim)',
  };

  async function send(p: TowerPrinter, carryOn: boolean, spool: string | null = null) {
    if (filament && spool === null) {
      picking = { printer: p, carryOn };
      return;
    }
    busyWith = p.id;
    const body = spool === null ? { printer: p.id, carry_on: carryOn } : { printer: p.id, carry_on: carryOn, spool };
    const a = await call('POST', `/api/prints/${encodeURIComponent(print.id)}/send`, body);
    busyWith = null;
    warning = null;
    picking = null;
    const short = a.ok ? null : ((a.body as { short?: FilamentShort | null } | null)?.short ?? null);
    if (a.ok) {
      shortOf = null;
      onsent();
    } else if (short) shortOf = { printer: p, carryOn, short };
    else said[p.id] = a.error;
  }

  async function wait(p: TowerPrinter) {
    const a = await call<{ place: number }>('POST', `/api/printers/${encodeURIComponent(p.id)}/line`);
    said[p.id] = a.ok ? `You’re number ${a.data.place} in line. POP tells the group chat when it’s your turn.` : a.error;
  }
</script>

{#if shortOf}
  {@const s = shortOf}
  <NotEnough
    job={jobName(print.filename.replace(/\.gcode\.3mf$/i, '.gcode'))}
    printer={s.printer.name}
    short={s.short}
    busy={busyWith !== null}
    onuse={(spool) => send(s.printer, s.carryOn, spool)}
    onpick={() => {
      // Read before it goes: `s` is shortOf, so null once it is.
      const { printer, carryOn } = s;
      shortOf = null;
      picking = { printer, carryOn };
    }}
    onclose={() => (shortOf = null)}
  />
{/if}

{#if picking}
  <SpoolPicker
    printer={picking.printer}
    {materials}
    busy={busyWith !== null}
    onpick={(s) => picking && send(picking.printer, picking.carryOn, s)}
    oncancel={() => (picking = null)}
  />
{/if}

<div class="choose" data-testid="choose">
  <header>
    <Button variant="secondary" aria-label="Back to your prints waiting" onclick={onback}><Icon name="back" size={30} /></Button>
    <h1>Where should <span use:sensitive={'file'}>{jobName(print.filename.replace(/\.gcode\.3mf$/i, '.gcode'))}</span> print?</h1>
  </header>
  <div class="grid">
    {#each ordered as p (p.id)}
      {@const k = kind(p)}
      {@const w = card(p, now)}
      <article class="card" class:hi={k === 'go'} data-testid="choose-printer" data-kind={k}>
        <div class="top">
          <PrinterDrawing kind="open" body="var(--pop-sage)" nozzle="var(--pop-coral)" size={96} part={k === 'wait' || k === 'bed' || k === 'hand'} label="{p.name}, {w.state}" />
          <div class="who">
            <h2>{p.name}</h2>
            <span style:color={COLOR[k]}><StatusSquare color={COLOR[k]} label={k === 'blocked' ? 'Can’t print here' : w.state} show /></span>
          </div>
        </div>
        <p class="sub muted">
          {#if k === 'blocked'}{failing(p, 'block')[0] ?? ''}
          {:else if k === 'warn'}{failing(p, 'warn').join(' ')}
          {:else if k === 'wait'}{w.right ? `Free ${w.right.replace(/^done /, '')}.` : 'Busy.'} You can wait in line for it.
          {:else if k === 'bed'}<span use:sensitive={'file'}>{w.job}</span> is still on the bed.
          {:else if k === 'hand'}{w.left}
          {:else if k === 'offline'}POP can’t reach it right now.
          {:else}{p.materials.length ? `Takes ${p.materials.join(', ')}.` : ''} Bed is clear.{/if}
        </p>
        {#if said[p.id]}<p class="said" role="status">{said[p.id]}</p>{/if}
        {#if k === 'go'}
          <Button variant="primary" disabled={busyWith !== null} onclick={() => send(p, false)}>{busyWith === p.id ? 'Sending…' : 'Print here'}</Button>
        {:else if k === 'warn'}
          {#if warning === p.id}
            <Button variant="primary" disabled={busyWith !== null} onclick={() => send(p, true)}>{busyWith === p.id ? 'Sending…' : 'Print here anyway'}</Button>
          {:else}
            <Button onclick={() => (warning = p.id)}>Print here?</Button>
          {/if}
        {:else if k === 'wait'}
          <Button size="sm" onclick={() => wait(p)}>Wait for this one</Button>
        {:else if k === 'bed'}
          <Button size="sm" onclick={() => onbed(p.id)}>I’ve cleared the bed</Button>
        {:else if k === 'hand'}
          <Button size="sm" onclick={() => onhand(p.id)}>See what happened</Button>
        {:else}
          <Button size="sm" disabled>{k === 'offline' ? 'Offline' : 'Can’t print here'}</Button>
        {/if}
      </article>
    {/each}
  </div>
</div>

<style>
  .choose {
    box-sizing: border-box;
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding: 120px 56px 40px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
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
  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 20px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 18px 20px;
    background: var(--pop-panel-2);
    border-radius: var(--pop-radius);
  }
  .card.hi {
    background: var(--pop-panel);
    box-shadow: var(--pop-shadow);
    outline: 3px solid var(--pop-butter);
    outline-offset: -3px;
  }
  .top {
    display: flex;
    gap: 16px;
    align-items: center;
  }
  .who {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 600;
  }
  .sub {
    margin: 0;
    font-size: 15px;
    line-height: 1.4;
    min-height: 42px;
  }
  .said {
    margin: 0;
    font-size: 15px;
  }
  .muted {
    color: var(--pop-muted);
  }
</style>
