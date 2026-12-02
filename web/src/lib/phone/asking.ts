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
