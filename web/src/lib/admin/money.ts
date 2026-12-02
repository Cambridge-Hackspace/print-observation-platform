// Money as the desk types it (#82): dollars and cents, to and from cents.

/** "22.00" for 2200. */
export function dollarsOf(cents: number): string {
  return `${Math.floor(cents / 100)}.${String(cents % 100).padStart(2, '0')}`;
}

/** Cents from what was typed: "22", "22.5", "22.50", "$22.50" or
 *  "1,022.50". Null for nothing typed; undefined for what isn't money. */
export function centsFrom(typed: string): number | null | undefined {
  const t = typed.trim().replace(/^\$/, '').replace(/,/g, '');
  if (t === '') return null;
  const m = /^(\d+)(?:\.(\d{1,2}))?$/.exec(t);
  if (!m) return undefined;
  return Number(m[1]) * 100 + Number((m[2] ?? '0').padEnd(2, '0'));
}
