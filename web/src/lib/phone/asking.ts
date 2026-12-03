// Colors members ask for (#81), as a phone shows them.

/** "Grace", "Grace and Alan", "Grace, Alan and 2 others": who backs a
 *  request, by first name, the asker first. */
export function backers(names: string[]): string {
  const first = names.map((n) => n.trim().split(/\s+/)[0] ?? n);
  if (first.length === 0) return 'No one';
  if (first.length === 1) return first[0]!;
  if (first.length === 2) return `${first[0]} and ${first[1]}`;
  if (first.length === 3) return `${first[0]}, ${first[1]} and ${first[2]}`;
  const more = first.length - 2;
  return `${first[0]}, ${first[1]} and ${more} others`;
}

/** The materials offered when asking: what the shelf has, then the usual
 *  ones it doesn't, each once. */
export function materialsToOffer(onShelf: string[]): string[] {
  const out: string[] = [];
  for (const m of [...onShelf, 'PLA', 'PETG', 'ABS', 'ASA', 'TPU']) {
    if (!out.some((x) => x.toLowerCase() === m.toLowerCase())) out.push(m);
  }
  return out;
}

/** Dollars and cents: "$18.00". */
export function dollars(cents: number): string {
  return `$${Math.floor(cents / 100)}.${String(cents % 100).padStart(2, '0')}`;
}

/** What is chipped in for a request on the wishlist (#83), in words, and
 *  how full its bar is when it has a goal. */
export function funding(r: {
  raised_cents: number;
  goal_cents: number | null;
  funded_at: number | null;
  ordered_at?: number | null;
  received_at?: number | null;
}): {
  words: string;
  fraction: number | null;
} {
  // Past chipping in (#85): where it is now.
  if (r.received_at != null) return { words: 'On the shelf', fraction: null };
  if (r.ordered_at != null) return { words: 'Ordered', fraction: null };
  if (r.funded_at !== null) return { words: 'Fully chipped in', fraction: 1 };
  if (r.goal_cents !== null) {
    return {
      words: `${dollars(r.raised_cents)} of ${dollars(r.goal_cents)} chipped in`,
      fraction: Math.min(1, r.raised_cents / r.goal_cents),
    };
  }
  if (r.raised_cents > 0) return { words: `${dollars(r.raised_cents)} chipped in`, fraction: null };
  return { words: 'On the space’s wishlist', fraction: null };
}
