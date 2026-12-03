// The filament on the shelf (#77), as the tower and phones show it: each
// material in each color, from BAM!, grouped by material.

import type { FilamentStock } from '../generated/FilamentStock';
import type { StockColor } from '../generated/StockColor';

/** What a spool of filament weighs when it is new: how full a tile's bar is
 *  drawn against. More than one full spool shows as full. */
export const FULL_SPOOL_G = 1000;

/** How a spool is drawn when BAM! gives no swatch: plain, not a guess. */
export const PLAIN = '#9aa892';

/** "640 g", or "2.1 kg" from a kilogram on. */
export function weight(grams: number): string {
  if (grams < 1000) return `${Math.round(grams)} g`;
  const kg = Math.round(grams / 100) / 10;
  return `${kg.toFixed(kg % 1 === 0 ? 0 : 1)} kg`;
}

/** How full its bar is, 0 to 1. */
export function fullness(c: StockColor): number {
  return Math.max(0, Math.min(1, c.grams / FULL_SPOOL_G));
}

/** Its name on the shelf: the color, or as near as BAM! says. */
export function colorName(c: StockColor): string {
  return c.color ?? 'Color not given';
}

/** The line under it: running low first, then who paid, then how many
 *  spools when there is more than one. */
export function note(c: StockColor): { text: string; tone: 'low' | 'plain' } {
  const parts: string[] = [];
  if (c.spools > 1) parts.push(`${c.spools} spools`);
  if (c.bought === 'space') parts.push('Bought by the space');
  if (c.bought === 'communal') parts.push('Bought together');
  if (c.running_low) return { text: ['Running low', ...parts].join(' · '), tone: 'low' };
  return { text: parts.join(' · '), tone: 'plain' };
}

export interface Group {
  /** The material, or "Other" for spools that don't say. */
  material: string;
  colors: StockColor[];
}

/** The shelf by material, in the order the server sends it (material, then
 *  color), those that name no material last. */
export function groups(stock: FilamentStock): Group[] {
  const out: Group[] = [];
  const other: StockColor[] = [];
  for (const c of stock.colors) {
    if (c.material === null) {
      other.push(c);
      continue;
    }
    const key = c.material.toLowerCase();
    const g = out.find((x) => x.material.toLowerCase() === key);
    if (g) g.colors.push(c);
    else out.push({ material: c.material, colors: [c] });
  }
  if (other.length > 0) out.push({ material: 'Other', colors: other });
  return out;
}
