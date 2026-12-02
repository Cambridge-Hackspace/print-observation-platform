// Editing a guide on the desk (#74): the pure part. Steps are named by ids
// the editor makes (s1, s2, ...), never typed; a step is chosen by its title.

import type { Guide } from '../generated/Guide';
import type { GuideStep } from '../generated/GuideStep';
import type { Then } from '../generated/Then';
import type { Walkable } from '../guides/walk';

/** A slug from a title: lowercase words joined by hyphens. */
export function slugFrom(title: string): string {
  return title
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

/** An id no step of `steps` has. */
export function freshId(steps: GuideStep[]): string {
  const taken = new Set(steps.map((s) => s.id));
  let n = steps.length + 1;
  while (taken.has(`s${n}`)) n++;
  return `s${n}`;
}

export function blank(): Guide {
  return {
    slug: '',
    title: '',
    status: 'draft',
    summary: '',
    start: 's1',
    steps: [{ id: 's1', title: '', body: '', image: null, then: { kind: 'done' } }],
  };
}

/** `g` with a new step after the others, ending the guide. */
export function addStep(g: Guide): Guide {
  const id = freshId(g.steps);
  return { ...g, steps: [...g.steps, { id, title: '', body: '', image: null, then: { kind: 'done' } }] };
}

/** Where a step that pointed at `gone` points now: it ends instead. */
function without(t: Then, gone: string): Then {
  if (t.kind === 'next' && t.step === gone) return { kind: 'done' };
  if (t.kind === 'question' && (t.yes === gone || t.no === gone)) return { kind: 'done' };
  return t;
}

/** `g` without step `id`: a step that led to it ends instead, and if it
 *  was the start, the first step left is. Which steps were changed. */
export function removeStep(g: Guide, id: string): { guide: Guide; changed: string[] } {
  const changed: string[] = [];
  const steps = g.steps
    .filter((s) => s.id !== id)
    .map((s) => {
      const then = without(s.then, id);
      if (then !== s.then) changed.push(s.id);
      return { ...s, then };
    });
  const start = g.start === id ? (steps[0]?.id ?? '') : g.start;
  return { guide: { ...g, steps, start }, changed };
}

/** A step's "then" of `kind`, keeping what it led to where it can. */
export function thenOf(kind: Then['kind'], was: Then, fallback: string): Then {
  const first = was.kind === 'next' ? was.step : was.kind === 'question' ? was.yes : fallback;
  if (kind === 'done') return { kind: 'done' };
  if (kind === 'next') return { kind: 'next', step: first };
  return { kind: 'question', yes: first, no: was.kind === 'question' ? was.no : fallback };
}

/** As much of `g` as can be drawn while it is being written: an answer that
 *  leads to no step ends there, so the preview never breaks. Null when it
 *  has no start. */
export function drawable(g: Walkable): Walkable | null {
  const ids = new Set(g.steps.map((s) => s.id));
  if (!ids.has(g.start)) return null;
  const ok = (id: string) => ids.has(id);
  return {
    start: g.start,
    steps: g.steps.map((s) => {
      const t = s.then;
      if (t.kind === 'next' && !ok(t.step)) return { ...s, then: { kind: 'done' } };
      if (t.kind === 'question' && (!ok(t.yes) || !ok(t.no))) return { ...s, then: { kind: 'done' } };
      return s;
    }),
  };
}

/** What a guide says to members on the desk's list. */
export function standing(g: { status: 'draft' | 'published'; changed: boolean }): string {
  if (g.status === 'draft') return 'Draft';
  return g.changed ? 'Published, with changes not yet published' : 'Published';
}
