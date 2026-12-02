// Editing a guide on the desk (#74).
import { describe, expect, it } from 'vitest';
import { addStep, blank, drawable, freshId, removeStep, slugFrom, standing, thenOf } from './guideEdit';
import { layout } from '../guides/layout';
import type { Guide } from '../generated/Guide';

const g: Guide = {
  slug: 'stringing',
  title: 'Stringing',
  status: 'draft',
  summary: '',
  start: 's1',
  steps: [
    { id: 's1', title: 'Hairs?', body: '', image: null, then: { kind: 'question', yes: 's2', no: 's3' } },
    { id: 's2', title: 'Dry it.', body: '', image: null, then: { kind: 'next', step: 's3' } },
    { id: 's3', title: 'Print the tower.', body: '', image: null, then: { kind: 'done' } },
  ],
};

describe('editing a guide', () => {
  it('makes a slug from a title', () => {
    expect(slugFrom('Stringing on PETG — at 245 °C!')).toBe('stringing-on-petg-at-245-c');
    expect(slugFrom('  Crème brûlée  ')).toBe('creme-brulee');
  });

  it('names a new step with an id no step has', () => {
    expect(freshId(g.steps)).toBe('s4');
    expect(freshId([{ ...g.steps[0]!, id: 's2' }])).toBe('s3');
    expect(addStep(g).steps.map((s) => s.id)).toEqual(['s1', 's2', 's3', 's4']);
    expect(blank().steps[0]!.id).toBe(blank().start);
  });

  it('removes a step, ending each one that led to it, and moves the start', () => {
    const r = removeStep(g, 's3');
    expect(r.changed).toEqual(['s1', 's2']);
    expect(r.guide.steps.map((s) => s.then)).toEqual([{ kind: 'done' }, { kind: 'done' }]);
    const s = removeStep(g, 's1');
    expect(s.guide.start).toBe('s2');
    expect(s.changed).toEqual([]);
  });

  it('changes what a step leads to, keeping where it went', () => {
    const q = g.steps[0]!.then;
    expect(thenOf('next', q, 's1')).toEqual({ kind: 'next', step: 's2' });
    expect(thenOf('question', { kind: 'next', step: 's3' }, 's1')).toEqual({ kind: 'question', yes: 's3', no: 's1' });
    expect(thenOf('done', q, 's1')).toEqual({ kind: 'done' });
  });

  it('draws a guide half written, ending each answer that leads nowhere', () => {
    const half: Guide = {
      ...g,
      steps: [{ ...g.steps[0]!, then: { kind: 'question', yes: 's2', no: 'nowhere' } }, g.steps[1]!, g.steps[2]!],
    };
    expect(() => layout(half)).toThrow();
    const d = drawable(half)!;
    expect(d.steps[0]!.then).toEqual({ kind: 'done' });
    expect(layout(d).boxes.map((b) => b.id)).toEqual(['s1']);
    expect(drawable(g)).toEqual({ start: g.start, steps: g.steps });
    expect(drawable({ ...g, start: 'gone' })).toBeNull();
  });

  it('says where a guide stands', () => {
    expect(standing({ status: 'draft', changed: false })).toBe('Draft');
    expect(standing({ status: 'published', changed: false })).toBe('Published');
    expect(standing({ status: 'published', changed: true })).toBe('Published, with changes not yet published');
  });
});
