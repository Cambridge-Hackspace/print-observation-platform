// The tower's filament screen (#57): how long ago something was asked for.

/** "today", "yesterday", "3 days ago", "last week", "2 weeks ago", "in
 *  March": round 6's words for when a request was made. */
export function since(at: number, now: Date): string {
  const asked = new Date(at * 1000);
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((day(now) - day(asked)) / 86_400_000);
  if (days <= 0) return 'today';
  if (days === 1) return 'yesterday';
  if (days < 7) return `${days} days ago`;
  if (days < 14) return 'last week';
  if (days < 28) return `${Math.floor(days / 7)} weeks ago`;
  return `in ${asked.toLocaleDateString('en-US', { month: 'long' })}`;
}
