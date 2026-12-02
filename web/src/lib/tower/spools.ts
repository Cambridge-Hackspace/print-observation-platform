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
