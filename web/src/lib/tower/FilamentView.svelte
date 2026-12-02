<script lang="ts">
  // The tower's filament screen (#77, round 6's "Filament"): what is on the
  // shelf, from BAM!, live. The requests beside it come with #57.
  import { Button, Icon } from '../design';
  import Shelf from '../filament/Shelf.svelte';
  import type { FilamentStock } from '../generated/FilamentStock';

  let {
    stock,
    onback,
  }: {
    stock: FilamentStock;
    onback: () => void;
  } = $props();
</script>

<div class="filament" data-testid="filament">
  <header>
    <Button variant="secondary" aria-label="Back to the printers" onclick={onback}><Icon name="back" size={30} /></Button>
    <h1>Filament</h1>
  </header>
  <main class="panel">
    <div class="head">
      <h2>On the shelf</h2>
      <span class="muted">Weighed when a spool goes back · from BAM!</span>
    </div>
    <Shelf {stock} />
  </main>
</div>

<style>
  .filament {
    box-sizing: border-box;
    height: 100vh;
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 28px 56px 32px;
    background: var(--pop-ground);
    color: var(--pop-text);
    font-family: var(--pop-font);
    overflow: auto;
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
  .panel {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 24px 26px;
    background: var(--pop-panel);
    border: 2.5px solid var(--pop-ink);
    border-radius: var(--pop-radius);
    box-shadow: var(--pop-shadow);
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
    flex-wrap: wrap;
  }
  h2 {
    margin: 0;
    font-size: 24px;
    font-weight: 600;
  }
  .muted {
    color: var(--pop-muted);
    font-size: 15px;
  }
</style>
