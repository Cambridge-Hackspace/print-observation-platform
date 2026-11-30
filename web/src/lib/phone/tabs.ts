// The phone app's sections (#60), as the address's hash names them, so the
// back button and a link both land on the right one. Watching a print (#61)
// is `#watch/<printer's BAM! id>`.

export type Tab = 'printers' | 'prints' | 'you';

export const TABS: readonly Tab[] = ['printers', 'prints', 'you'];

/** The section `hash` names; the printers for anything else. */
export function tabFrom(hash: string): Tab {
  const t = hash.replace(/^#/, '');
  return (TABS as readonly string[]).includes(t) ? (t as Tab) : 'printers';
}

/** The printer `hash` watches, if it watches one. */
export function watching(hash: string): string | null {
  const m = /^#watch\/(.+)$/.exec(hash);
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]!);
  } catch {
    return null;
  }
}

/** The hash that watches `printer`. */
export function watchHash(printer: string): string {
  return `#watch/${encodeURIComponent(printer)}`;
}

/** Where a phone follows `printer`, from POP's public address: the address a
 *  kiosk's QR code for that print holds (#65). */
export function followUrl(publicUrl: string, printer: string): string {
  return new URL(watchHash(printer), publicUrl).toString();
}

/** The token of an emailed link to confirm an address (#70), if `hash` is
 *  one: `#confirm-email/<token>`. */
export function confirming(hash: string): string | null {
  const m = /^#confirm-email\/([0-9a-f]{64})$/.exec(hash);
  return m ? m[1]! : null;
}
