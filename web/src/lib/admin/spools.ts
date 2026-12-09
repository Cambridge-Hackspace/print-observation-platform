// A spool POP adds to BAM! (#259), as an admin types it in: checked here so
// a mistake is said before BAM! is asked, in the same words POP's own
// refusals use.
import type { Bought } from '../generated/Bought';
import type { NewSpool } from '../generated/NewSpool';

/** What is typed for a new spool, as typed. */
export interface Fresh {
  name: string;
  brand: string;
  grams: string;
  swatch: string;
  tare: string;
}

const whole = /^\d+$/;
const color = /^#[0-9a-fA-F]{6}$/;

/** The spool to send, or what is wrong with what was typed. */
export function newSpool(f: Fresh, bought: Bought): NewSpool | string {
  const name = f.name.trim();
  if (name === '') return 'Give the spool a name, as BAM! will list it.';
  const grams = f.grams.trim();
  if (!whole.test(grams) || Number(grams) < 1 || Number(grams) > 10000) return 'Give the grams on the spool, from 1 to 10000.';
  const tare = f.tare.trim();
  if (tare !== '' && (!whole.test(tare) || Number(tare) > 10000)) return 'Give what the spool weighs empty in whole grams, or leave it empty.';
  const swatch = f.swatch.trim();
  if (swatch !== '' && !color.test(swatch)) return 'Give the swatch as #RRGGBB, or leave it empty.';
  const brand = f.brand.trim();
  return {
    name,
    brand: brand === '' ? null : brand,
    bought,
    swatch: swatch === '' ? null : swatch.toLowerCase(),
    tare: tare === '' ? null : Number(tare),
    grams: Number(grams),
  };
}
