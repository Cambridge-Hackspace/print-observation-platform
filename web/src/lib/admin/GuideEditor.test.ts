// @vitest-environment jsdom
// Writing and editing a guide on the desk (#74).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor, within } from '@testing-library/svelte';
import GuideEditor from './GuideEditor.svelte';
import Guides from './Guides.svelte';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

type Call = { method: string; url: string; body: unknown };

const stringing = {
  slug: 'stringing',
  title: 'Stringing',
  status: 'published',
  changed: false,
  summary: 'Fine hairs.',
  start: 's1',
  steps: [
    { id: 's1', title: 'Hairs?', body: '', image: null, then: { kind: 'question', yes: 's2', no: 's3' } },
    { id: 's2', title: 'Dry it.', body: '', image: null, then: { kind: 'done' } },
    { id: 's3', title: 'Not stringing.', body: '', image: null, then: { kind: 'done' } },
  ],
};

function pop(answers: Record<string, () => Response> = {}) {
  const calls: Call[] = [];
  let kept: Record<string, unknown> = { ...stringing };
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      const body = init.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ method, url, body });
      const key = `${method} ${url}`;
      if (answers[key]) return answers[key]!();
      const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
      if (key === 'GET /api/admin/guides') return json([{ ...kept, updated_at: 1 }]);
      if (method === 'GET' && url.startsWith('/api/admin/guides/')) return json(kept);
      if (method === 'POST' && url === '/api/admin/guides') {
        kept = { ...body, changed: false };
        return json(body, 201);
      }
      if (method === 'PUT') {
        const live = kept.status === 'published';
        kept = { ...body, status: live || body.status === 'published' ? 'published' : 'draft', changed: live && body.status === 'draft' };
        return json(body);
      }
      if (method === 'POST' && url.endsWith('/unpublish')) {
        kept = { ...kept, status: 'draft', changed: false };
        return new Response(null, { status: 204 });
      }
      return json({ error: 'no such route' }, 404);
    }),
  );
  return calls;
}

describe('the guide editor', () => {
  it('writes a new guide: its address from its title, a question and where each answer leads', async () => {
    const calls = pop();
    const r = render(GuideEditor, { slug: null });
    await fireEvent.input(r.getByLabelText('Title'), { target: { value: 'Warping on ABS' } });
    expect((r.getByLabelText(/Address/) as HTMLInputElement).value).toBe('warping-on-abs');
    await fireEvent.input(r.getByLabelText('What it fixes, in one sentence'), { target: { value: 'Corners lift.' } });
    const first = within(r.getByTestId('step-s1'));
    await fireEvent.input(first.getByLabelText(/question/), { target: { value: 'Is the bed clean?' } });
    await fireEvent.click(r.getByRole('button', { name: 'Add a step' }));
    await fireEvent.input(within(r.getByTestId('step-s2')).getByLabelText(/question/), { target: { value: 'Clean it.' } });
    await fireEvent.click(r.getByRole('button', { name: 'Add a step' }));
    await fireEvent.input(within(r.getByTestId('step-s3')).getByLabelText(/question/), { target: { value: 'Use a brim.' } });
    await fireEvent.change(first.getByLabelText('Then'), { target: { value: 'question' } });
    await fireEvent.change(first.getByLabelText('Yes'), { target: { value: 's3' } });
    await fireEvent.change(first.getByLabelText('No'), { target: { value: 's2' } });
    // Drawn as it's written: three boxes.
    await waitFor(() => expect(r.getByTestId('guide-map').querySelectorAll('[data-step]')).toHaveLength(3));
    // An image waits for the guide to be saved.
    expect((first.getByLabelText(/Image/) as HTMLInputElement).disabled).toBe(true);
    await fireEvent.click(r.getByRole('button', { name: 'Save as a draft' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Saved as a draft. Only admins see it.'));
    expect(calls.find((c) => c.method === 'POST')).toEqual({
      method: 'POST',
      url: '/api/admin/guides',
      body: {
        slug: 'warping-on-abs',
        title: 'Warping on ABS',
        status: 'draft',
        summary: 'Corners lift.',
        start: 's1',
        steps: [
          { id: 's1', title: 'Is the bed clean?', body: '', image: null, then: { kind: 'question', yes: 's3', no: 's2' } },
          { id: 's2', title: 'Clean it.', body: '', image: null, then: { kind: 'done' } },
          { id: 's3', title: 'Use a brim.', body: '', image: null, then: { kind: 'done' } },
        ],
      },
    });
    // Saved, it's edited where it's kept, and an image can be added.
    expect((within(r.getByTestId('step-s1')).getByLabelText(/Image/) as HTMLInputElement).disabled).toBe(false);
  });

  it('shows what POP refused, by step', async () => {
    pop({
      'POST /api/admin/guides': () =>
        new Response(
          JSON.stringify({
            error: 'the guide has problems',
            problems: [
              { step: null, problem: 'a guide needs a title' },
              { step: 's1', problem: 'a step needs a title' },
            ],
          }),
          { status: 422 },
        ),
    });
    const r = render(GuideEditor, { slug: null });
    await fireEvent.click(r.getByRole('button', { name: 'Publish' }));
    await waitFor(() => expect(r.getAllByRole('alert').map((a) => a.textContent)).toContain('the guide has problems'));
    expect(r.container.querySelector('.problems')!.textContent).toBe('a guide needs a title');
    expect(within(r.getByTestId('step-s1')).getByRole('alert').textContent).toBe('a step needs a title');
  });

  it('keeps an edit to a published guide from members until it is published, and takes it back to a draft', async () => {
    const calls = pop();
    const r = render(GuideEditor, { slug: 'stringing' });
    await waitFor(() => expect(r.getByTestId('standing').textContent).toBe('Published'));
    await fireEvent.input(within(r.getByTestId('step-s2')).getByLabelText(/question/), { target: { value: 'Dry it for 4 hours.' } });
    await fireEvent.click(r.getByRole('button', { name: 'Save without publishing' }));
    await waitFor(() =>
      expect(r.getByRole('status').textContent).toBe('Saved. Members still see the published guide until you publish this.'),
    );
    expect(r.getByTestId('standing').textContent).toBe('Published, with changes not yet published');
    const put = calls.find((c) => c.method === 'PUT')!;
    expect(put.url).toBe('/api/admin/guides/stringing');
    expect((put.body as { status: string }).status).toBe('draft');
    await fireEvent.click(r.getByRole('button', { name: 'Publish the changes' }));
    await waitFor(() => expect(r.getByRole('status').textContent).toBe('Published: members see it now.'));
    await fireEvent.click(r.getByRole('button', { name: 'Take it back to a draft' }));
    await waitFor(() => expect(r.getByTestId('standing').textContent).toBe('Draft'));
    expect(calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${c.url}`)).toEqual([
      'PUT /api/admin/guides/stringing',
      'PUT /api/admin/guides/stringing',
      'POST /api/admin/guides/stringing/unpublish',
    ]);
  });

  it('removes a step, ending each that led to it', async () => {
    pop();
    const r = render(GuideEditor, { slug: 'stringing' });
    await waitFor(() => expect(r.getByTestId('step-s3')).toBeTruthy());
    await fireEvent.click(within(r.getByTestId('step-s3')).getByRole('button', { name: 'Remove this step' }));
    expect(r.queryByTestId('step-s3')).toBeNull();
    expect(r.getByRole('status').textContent).toBe('Removed. Hairs? now ends the guide instead.');
  });

  it('lists the guides, where each stands, and opens one', async () => {
    pop();
    const r = render(Guides);
    await waitFor(() => expect(r.getByTestId('standing-stringing').textContent).toBe('Published'));
    await fireEvent.click(r.getByRole('button', { name: 'Stringing' }));
    await waitFor(() => expect(r.getByTestId('guide-editor')).toBeTruthy());
    await fireEvent.click(r.getByRole('button', { name: 'Back to the guides' }));
    await waitFor(() => expect(r.getByTestId('guides').textContent).toContain('Write a guide'));
  });
});
