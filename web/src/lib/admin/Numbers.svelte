<script lang="ts">
  // Today's numbers (#88, round 6's desk): prints started, prints that
  // needed a hand, and filament used, today and over the past week. Counted
  // from prints sent through POP; a day starts at midnight by this screen's
  // clock, which is the space's.
  import { onMount } from 'svelte';
  import { call } from '../api';
  import type { TodaysNumbers } from '../generated/TodaysNumbers';
  import type { Numbers } from '../generated/Numbers';
  import { grams } from '../phone/waiting';
  import { since } from './numbers';

  let { now = () => new Date() }: { now?: () => Date } = $props();

  let numbers: TodaysNumbers | null = $state(null);
  let problem: string | null = $state(null);

  onMount(async () => {
    const s = since(now());
    const a = await call<TodaysNumbers>('GET', `/api/admin/numbers?today=${s.today}&week=${s.week}`);
    if (a.ok) numbers = a.data;
    else problem = a.error;
  });

  const kg = (g: number) => (g >= 1000 ? `${(g / 1000).toFixed(1)} kg` : grams(g));
</script>

{#snippet tiles(n: Numbers, label: string)}
  <div class="period">
    <h3>{label}</h3>
    <div class="tiles">
      <div class="tile"><span class="big" data-testid="started">{n.started}</span><span class="muted">{n.started === 1 ? 'print' : 'prints'} started</span></div>
      <div class="tile"><span class="big" data-testid="needed-hand">{n.needed_hand}</span><span class="muted">needed a hand</span></div>
      <div class="tile"><span class="big" data-testid="filament">{kg(n.grams)}</span><span class="muted">filament used</span></div>
    </div>
  </div>
{/snippet}

<section class="numbers" data-testid="numbers" aria-labelledby="numbers-h">
  <div class="head">
    <h2 id="numbers-h">Today’s numbers</h2>
    <span class="muted">Prints sent through POP, and the filament their files said they’d use.</span>
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if numbers}
    <div class="row">
      {@render tiles(numbers.today, 'Today')}
      {@render tiles(numbers.week, 'Past week')}
    </div>
  {:else if !problem}
    <p class="muted" role="status">Loading…</p>
  {/if}
</section>

<style>
  .numbers {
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
    margin: 0 0 8px;
    font-size: 16px;
    font-weight: 500;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 24px;
  }
  .period {
    flex: 1 1 18rem;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
  }
  .tile {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px 14px;
    background: var(--pop-panel-2);
    border-radius: 4px;
  }
  .big {
    font-size: 26px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .muted {
    color: var(--pop-muted);
    font-size: 13.5px;
  }
  .problem {
    margin: 0;
    padding: 10px 14px;
    background: var(--pop-coral);
    color: var(--pop-ink);
    border-radius: 4px;
  }
</style>
