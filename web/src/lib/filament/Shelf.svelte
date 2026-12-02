<script lang="ts">
  // The filament on the shelf (#77, round 6's "On the shelf"): each material
  // in each color, with its spool drawn in its color, what it weighs, and a
  // bar against a full spool. For the tower, and smaller on a phone.
  import { Spool } from '../design';
  import type { FilamentStock } from '../generated/FilamentStock';
  import { colorName, fullness, groups, note, PLAIN, weight } from './stock';

  let {
    stock,
    compact = false,
  }: {
    stock: FilamentStock;
    /** Smaller, in one column: a phone's. */
    compact?: boolean;
  } = $props();

  const shelf = $derived(groups(stock));
</script>

<div class="shelf" class:compact data-testid="shelf">
  {#if !stock.live}
    <p class="muted stale" role="status">As BAM! last said: POP can’t reach it right now.</p>
  {/if}
  {#if shelf.length === 0}
    <p class="muted">Nothing on the shelf yet.</p>
  {/if}
  {#each shelf as g (g.material)}
    <section aria-label={g.material}>
      <h3 class="muted">{g.material}</h3>
      <ul>
        {#each g.colors as c, i (`${c.color}-${i}`)}
          {@const n = note(c)}
          {@const swatch = c.swatch ?? PLAIN}
          <li class="tile" data-testid="shelf-color">
            <Spool color={swatch} frac={fullness(c)} size={compact ? 40 : 48} label="{colorName(c)} {g.material}" />
            <div class="what">
              <div class="top">
                <span class="name">{colorName(c)}</span>
                <span class="grams">{weight(c.grams)}</span>
              </div>
              <div class="bar" aria-hidden="true"><i style:width="{fullness(c) * 100}%" style:background={swatch}></i></div>
              <span class="note" class:low={n.tone === 'low'}>{n.text}&#8203;</span>
            </div>
          </li>
        {/each}
      </ul>
    </section>
  {/each}
</div>

<style>
  .shelf {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  h3 {
    margin: 0;
    font-size: 15px;
    font-weight: 400;
  }
  ul {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .compact ul {
    grid-template-columns: minmax(0, 1fr);
  }
  .tile {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 14px;
    background: var(--pop-panel-2);
    border: 2px solid var(--pop-ink);
    border-radius: var(--pop-radius);
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: 1;
    min-width: 0;
  }
  .top {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .name {
    font-size: 17px;
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .grams {
    font-size: 16px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .bar {
    height: 10px;
    border: 2px solid var(--pop-ink);
    border-radius: 3px;
    background: var(--pop-soil);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
  }
  .note {
    font-size: 13.5px;
    color: var(--pop-muted);
  }
  .note.low {
    color: var(--pop-coral);
  }
  .muted {
    color: var(--pop-muted);
  }
  .stale {
    margin: 0;
    font-size: 15px;
  }
  p {
    margin: 0;
  }
</style>
