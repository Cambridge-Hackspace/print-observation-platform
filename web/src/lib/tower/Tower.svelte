<script lang="ts">
  // The tower's home screen (#49), following the live stream.
  import { onDestroy, onMount } from 'svelte';
  import { call } from '../api';
  import { Button } from '../design';
  import type { SessionInfo } from '../generated/SessionInfo';
  import { follow, type Connection } from '../live';
  import { empty, reduce } from '../screen';
  import TowerView from './TowerView.svelte';
  import HandView from './HandView.svelte';
  import BedView from './BedView.svelte';
  import { toldAbout } from './hand';
  import KioskCamera from './KioskCamera.svelte';
  import { startCheckins } from './checkin';
  import KioskSignIn from './KioskSignIn.svelte';
  import KioskSession from './KioskSession.svelte';
  import MemberHome from './MemberHome.svelte';
  import WaitingView from './WaitingView.svelte';
  import ChooseView from './ChooseView.svelte';
  import FilamentView from './FilamentView.svelte';
  import WeighView from './WeighView.svelte';
  import type { Print } from '../generated/Print';
  import CardTap from './CardTap.svelte';
  import { watchTaps } from './taps';
  import type { TapView } from '../generated/TapView';

  let connection: Connection = $state('connecting');
  let screen = $state(empty());
  let now = $state(new Date());
  /** The printer whose "needs a hand" screen is open (#55), by id. */
  let open: string | null = $state(null);
  /** The printer whose bed is being cleared (#47), by id. */
  let bed: string | null = $state(null);
  /** The printer whose camera is open, full screen (#58), by id. */
  let watching: string | null = $state(null);
  /** Whether the filament on the shelf is open (#77), and a spool being
   *  weighed back in there (#79). */
  let shelf = $state(false);
  let weighing = $state(false);
  /** Who is signed in here (#12), and whether the sign-in screen is up. */
  let session: SessionInfo | null = $state(null);
  let signingIn = $state(false);
  /** Signed in, on the member's own screen (#50) rather than every printer. */
  let home = $state(false);
  /** Choosing a print to start (#52), and then its printer (#53). */
  let waiting = $state(false);
  let choosing: Print | null = $state(null);
  /** A card tap at this kiosk's reader (#19), while it is being shown. */
  let tap: TapView | null = $state(null);
  /** Bumped at each tap, so a new one replaces what is up rather than adding to it. */
  let tapN = $state(0);

  // A reload keeps a session that is still going.
  onMount(async () => {
    const a = await call<SessionInfo>('GET', '/api/session');
    if (a.ok) {
      session = a.data;
      home = true;
    }
  });

  const stop = follow('/api/events', {
    connection: (c) => (connection = c),
    event: (e) => (screen = reduce(screen, e)),
  });
  const tick = setInterval(() => (now = new Date()), 15_000);
  // This screen vouches for the space's network, if it is an enrolled kiosk (#12).
  const stopCheckins = startCheckins();
  // A tap at its card reader signs a member in here (#19).
  const stopTaps = watchTaps((t) => {
    tap = t;
    tapN += 1;
  });
  onDestroy(() => {
    stop();
    clearInterval(tick);
    stopCheckins();
    stopTaps();
  });
</script>

{#if signingIn}
  <KioskSignIn
    onsignedin={(s) => {
      session = s;
      signingIn = false;
      // Signed in from a printer's screen or the shelf, back to it;
      // otherwise home. From the shelf, to weigh a spool, as asked.
      home = bed === null && !shelf;
      if (shelf) weighing = true;
    }}
    oncancel={() => (signingIn = false)}
  />
{:else if watching !== null}
  <KioskCamera printer={screen.printers.find((p) => p.id === watching)} onback={() => (watching = null)} />
{:else if session !== null && home && bed === null && open === null && choosing !== null}
  <ChooseView
    print={choosing}
    printers={screen.printers}
    {now}
    onback={() => (choosing = null)}
    onsent={() => {
      choosing = null;
      waiting = false;
    }}
    onbed={(id) => (bed = id)}
    onhand={(id) => (open = id)}
    filament={screen.filament !== null}
  />
{:else if session !== null && home && bed === null && open === null && waiting}
  <WaitingView onback={() => (waiting = false)} onchoose={(p) => (choosing = p)} />
{:else if session !== null && home && bed === null && open === null}
  <MemberHome
    printers={screen.printers}
    {now}
    onnew={() => (waiting = true)}
    onprinters={() => (home = false)}
    oncamera={(id) => (watching = id)}
    onbed={(id) => (bed = id)}
    onfilament={screen.filament === null
      ? null
      : () => {
          home = false;
          shelf = true;
        }}
  />
{:else if bed !== null}
  <BedView
    printer={screen.printers.find((p) => p.id === bed)}
    {session}
    onback={() => (bed = null)}
    onsignin={() => (signingIn = true)}
  />
{:else if open === null && shelf && screen.filament !== null && weighing && session !== null}
  <WeighView onback={() => (weighing = false)} />
{:else if open === null && shelf && screen.filament !== null}
  <FilamentView
    signedIn={session !== null}
    {now}
    stock={screen.filament}
    onback={() => (shelf = false)}
    onweigh={() => (session !== null ? (weighing = true) : (signingIn = true))}
  />
{:else if open === null}
  <TowerView
    {screen}
    {connection}
    {now}
    onopen={(id) => (open = id)}
    onbed={(id) => (bed = id)}
    oncamera={(id) => (watching = id)}
    onfilament={() => (shelf = true)}
  />
{:else}
  <HandView
    printer={screen.printers.find((p) => p.id === open)}
    told={toldAbout(screen.told, open)}
    onback={() => (open = null)}
  />
{/if}

{#if tap !== null}
  {#key tapN}
    <CardTap
      {tap}
      onsignedin={(s) => {
        session = s;
        signingIn = false;
        tap = null;
        home = true;
      }}
      ondone={() => (tap = null)}
    />
  {/key}
{/if}

{#if session !== null && !signingIn}
  <KioskSession
    {session}
    onsignedout={() => {
      session = null;
      home = false;
      waiting = false;
      choosing = null;
    }}
    onhome={home && bed === null && watching === null && open === null && !waiting && choosing === null
      ? undefined
      : () => {
          bed = open = watching = choosing = null;
          waiting = false;
          home = true;
        }}
  />
{:else if !signingIn}
  <div class="signin"><Button size="md" onclick={() => (signingIn = true)}>Sign in</Button></div>
{/if}

<style>
  .signin {
    position: fixed;
    top: calc(env(safe-area-inset-top, 0px) + 16px);
    right: 16px;
    z-index: 10;
  }
</style>
