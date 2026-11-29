// Today's numbers (#88), pure so it is tested without a browser.

/** Local midnight today, and six days before it, as Unix times: a day by
 *  this screen's clock, which is the space's, so "today" is the space's. */
export function since(d: Date): { today: number; week: number } {
  const midnight = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const week = new Date(d.getFullYear(), d.getMonth(), d.getDate() - 6);
  return { today: Math.floor(midnight.getTime() / 1000), week: Math.floor(week.getTime() / 1000) };
}
