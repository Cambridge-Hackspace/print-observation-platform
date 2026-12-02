// Your prints (#41), pure so it is tested without a browser: what POP read
// from a sliced file, in words, and how long a print waits.
import type { Print } from '../generated/Print';
import type { PrintPlate } from '../generated/PrintPlate';
import { duration } from '../tower/need';

/** What the file picker offers: G-code, binary G-code (#206), and the
 *  archive a .gcode.3mf is, whose last ending is all a browser matches. */
export const ACCEPT = '.gcode,.bgcode,.3mf';

/** "1.2 g", "37 g", "1,240 g". */
export function grams(g: number): string {
  return g < 10 ? `${g.toFixed(1)} g` : `${Math.round(g).toLocaleString('en-US')} g`;
}

/** One plate's facts, each a short phrase, in the order a member checks
 *  them: which printer it was sliced for, how long, what filament, and
 *  which slicer. Whatever the file did not say is left out. */
export function facts(p: PrintPlate): string[] {
  const out: string[] = [];
  if (p.printer_model) out.push(`for ${p.printer_model}`);
  if (p.nozzles_mm.length > 0) out.push(`${p.nozzles_mm.map((n) => `${n} mm`).join(' + ')} nozzle`);
  if (p.estimated_seconds !== null) out.push(`about ${duration(p.estimated_seconds)}`);
  const materials = [...new Set(p.filaments.map((f) => f.material).filter((m): m is string => m !== null))];
  const weight = p.total_grams ?? sum(p.filaments.map((f) => f.grams));
  if (materials.length > 0 || weight !== null) {
    out.push([materials.join(' + '), weight === null ? null : grams(weight)].filter(Boolean).join(', '));
  }
  if (p.slicer) out.push(`sliced in ${p.slicer}`);
  return out;
}

function sum(xs: (number | null)[]): number | null {
  const known = xs.filter((x): x is number => x !== null);
  return known.length === 0 ? null : known.reduce((a, b) => a + b, 0);
}

/** How long `print` waits to be sent before POP deletes it: "waits 13 more
 *  days", "waits until tomorrow", "waits 5 more hours". */
export function waits(print: Print, nowMs: number): string {
  const s = print.expires_at - nowMs / 1000;
  if (s <= 0) return 'is being deleted';
  const hours = Math.ceil(s / 3600);
  if (hours < 24) return `waits ${hours} more hour${hours === 1 ? '' : 's'}`;
  const days = Math.floor(s / 86400);
  return days === 1 ? 'waits until tomorrow' : `waits ${days} more days`;
}

/** The print's waiting ones first, newest first, then the expired. */
export function ordered(prints: readonly Print[]): Print[] {
  return [...prints].sort(
    (a, b) => Number(a.expired_at !== null) - Number(b.expired_at !== null) || b.created_at - a.created_at,
  );
}
