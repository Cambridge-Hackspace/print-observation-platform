<script lang="ts">
  // The tower's filament screen (#77, #57, round 6's "Filament"): what is on
  // the shelf, from BAM!, live, and beside it what members are asking for.
  import { Button, Icon } from '../design';
  import Shelf from '../filament/Shelf.svelte';
  import ShelfRequests from './ShelfRequests.svelte';
  import type { FilamentStock } from '../generated/FilamentStock';

  let {
    stock,
    onback,
    onweigh,
    signedIn = false,
    now = new Date(),
  }: {
    stock: FilamentStock;
    /** Under the signed-in bar (KioskSession), which takes the top; and
     *  able to ask for a color, or back one. */
    signedIn?: boolean;
    now?: Date;
    onback: () => void;
    /** Weigh a spool going back on the shelf (#79). */
    onweigh: () => void;
  } = $props();
</script>

<div class="filament" class:under={signedIn} data-testid="filament">
  <header>
    <Button variant="secondary" aria-label="Back to the printers" onclick={onback}><Icon name="back" size={30} /></Button>
    <h1>Filament</h1>
    <span class="grow"></span>
    <Button onclick={onweigh}>Weigh a spool back in</Button>
  </header>
  <div class="side-by-side">
    <main class="panel">
      <div class="head">
        <h2>On the shelf</h2>
        <span class="muted">Weighed when a spool goes back · from BAM!</span>
      </div>
      <Shelf {stock} />
    </main>
    <ShelfRequests {signedIn} {now} materials={[...new Set(stock.colors.map((c) => c.material).filter((m): m is string => m !== null))]} />
  </div>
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
  .under {
    padding-top: 120px;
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
  .grow {
    flex: 1;
  }
  .side-by-side {
    display: flex;
    gap: 24px;
    align-items: flex-start;
    min-height: 0;
  }
  .panel {
    flex: 1;
    min-width: 0;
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
