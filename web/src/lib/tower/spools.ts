// Which spools to offer for a print (#78).

import type { Spool } from '../generated/Spool';

/** The spools a print sliced for `materials` can be sent from, as the
 *  server allows: one of its material, or one that doesn't say its
 *  material. A print that doesn't say can use any. */
export function forMaterials(spools: Spool[], materials: string[]): Spool[] {
  const wanted = materials.map((m) => m.trim().toLowerCase()).filter(Boolean);
  return spools.filter((s) => {
    const m = s.material?.trim().toLowerCase();
    return wanted.length === 0 || m === undefined || wanted.every((w) => w === m);
  });
}

/** The spools a print too big for its spool could use instead (#54): of
 *  its material, not the one that was short, with at least what it needs;
 *  its own color first, then the fullest. */
export function enoughFor(
  spools: Spool[],
  short: { spool: string; material: string | null; color: string | null; needed: number },
): Spool[] {
  const same = (a: string | null, b: string | null) => (a ?? '').trim().toLowerCase() === (b ?? '').trim().toLowerCase();
  return spools
    .filter((s) => s.id !== short.spool && s.grams >= short.needed)
    .filter((s) => short.material === null || s.material === null || same(s.material, short.material))
    .sort((a, b) => Number(same(b.color, short.color)) - Number(same(a.color, short.color)) || b.grams - a.grams);
}
