// Weighing a spool back in (#79): what the scale says, typed on the kiosk's
// keypad, and what of it is filament. Pure, so it is tested without a screen.

/** The most a scale is taken to say, as the server takes it. */
export const MOST_GRAMS = 100_000;

/** `digits` after pressing `key`: a digit, or ⌫ to take one off. Never a
 *  leading zero, and never more than the most a scale says. */
export function press(digits: string, key: string): string {
  if (key === '⌫') return digits.slice(0, -1);
  if (!/^[0-9]$/.test(key)) return digits;
  const next = digits === '0' ? key : digits + key;
  return Number(next) > MOST_GRAMS ? digits : next;
}

/** What the scale says is filament: all of it, or less the empty spool when
 *  it was weighed on its reel. Null when that can't be said. */
export function filament(digits: string, withSpool: boolean, tare: number | null): number | null {
  if (digits === '') return null;
  const grams = Number(digits);
  if (!withSpool) return grams;
  if (tare === null || grams < tare) return null;
  return grams - tare;
}
