<script lang="ts">
  // Writing and editing a guide (#74): its steps, the questions and where
  // each answer leads, and images, with the flowchart drawn as it's written.
  // Saved as a draft until it's published; a published guide's edits reach
  // members only once they're published.
  import { onMount } from 'svelte';
  import { Button } from '../design';
  import { call } from '../api';
  import GuideMap from '../guides/GuideMap.svelte';
  import { begin } from '../guides/walk';
  import type { AdminGuide } from '../generated/AdminGuide';
  import type { Guide } from '../generated/Guide';
  import type { GuideProblem } from '../generated/GuideProblem';
  import type { GuideImage } from '../generated/GuideImage';
  import type { Then } from '../generated/Then';
  import { addStep, blank, drawable, removeStep, slugFrom, standing, thenOf } from './guideEdit';

  let { slug = null, onclose = () => {} }: { slug?: string | null; onclose?: () => void } = $props();

  /** Where it is kept now: none until a new guide is first saved. */
  let saved: string | null = $state(null);
  let guide: Guide = $state(blank());
  let changed = $state(false);
  let slugTouched = $state(false);
  let problems: GuideProblem[] = $state([]);
  let problem: string | null = $state(null);
  let confirmed: string | null = $state(null);
  let busy = $state(false);

  const preview = $derived(drawable(guide));
  const titleOf = (id: string) => guide.steps.find((s) => s.id === id)?.title || `Step ${guide.steps.findIndex((s) => s.id === id) + 1}`;

  async function load(at: string) {
    const a = await call<AdminGuide>('GET', `/api/admin/guides/${encodeURIComponent(at)}`);
    if (!a.ok) {
      problem = a.error;
      return;
    }
    const { changed: c, ...g } = a.data;
    guide = g;
    changed = c;
    saved = at;
    slugTouched = true;
  }
  onMount(() => {
    if (slug) load(slug);
  });

  function setTitle(t: string) {
    guide.title = t;
    if (!slugTouched) guide.slug = slugFrom(t);
  }

  async function save(status: 'draft' | 'published') {
    busy = true;
    problem = null;
    problems = [];
    confirmed = null;
    const body = { ...guide, status };
    const a = saved
      ? await call<Guide>('PUT', `/api/admin/guides/${encodeURIComponent(saved)}`, body)
      : await call<Guide>('POST', '/api/admin/guides', body);
    busy = false;
    if (!a.ok) {
      problem = a.error;
      const more = (a.body as { problems?: GuideProblem[] } | undefined)?.problems;
      if (Array.isArray(more)) problems = more;
      return;
    }
    const wasLive = guide.status === 'published';
    await load(guide.slug);
    confirmed =
      status === 'published'
        ? 'Published: members see it now.'
        : wasLive
          ? 'Saved. Members still see the published guide until you publish this.'
          : 'Saved as a draft. Only admins see it.';
  }

  async function unpublish() {
    if (!saved) return;
    busy = true;
    problem = null;
    const a = await call('POST', `/api/admin/guides/${encodeURIComponent(saved)}/unpublish`);
    busy = false;
    if (!a.ok) {
      problem = a.error;
      return;
    }
    await load(saved);
    confirmed = 'Back to a draft: only admins see it.';
  }

  function remove(id: string) {
    const r = removeStep(guide, id);
    guide = r.guide;
    confirmed = r.changed.length
      ? `Removed. ${r.changed.map(titleOf).join(', ')} now end${r.changed.length === 1 ? 's' : ''} the guide instead.`
      : 'Removed.';
  }

  function setThen(i: number, kind: Then['kind']) {
    const s = guide.steps[i]!;
    const other = guide.steps.find((x) => x.id !== s.id)?.id ?? s.id;
    s.then = thenOf(kind, s.then, other);
  }

  async function addImage(i: number, file: File | undefined) {
    if (!file || !saved) return;
    problem = null;
    const bytes = new Uint8Array(await file.arrayBuffer());
    let bin = '';
    for (const b of bytes) bin += String.fromCharCode(b);
    const a = await call<GuideImage>('POST', `/api/admin/guides/${encodeURIComponent(saved)}/images`, {
      content_type: file.type,
      data_base64: btoa(bin),
    });
    if (!a.ok) problem = a.error;
    else guide.steps[i]!.image = a.data.id;
  }

  const problemsOf = (id: string | null) => problems.filter((p) => p.step === id);
</script>

<section class="editor" data-testid="guide-editor" aria-labelledby="ge-h">
  <div class="head">
    <h3 id="ge-h">{saved ? `Editing ${guide.title || 'a guide'}` : 'A new guide'}</h3>
    {#if saved}<span class="muted" data-testid="standing">{standing({ status: guide.status, changed })}</span>{/if}
    <Button size="sm" onclick={onclose}>Back to the guides</Button>
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  {#if problemsOf(null).length}
    <ul class="problems">{#each problemsOf(null) as p}<li>{p.problem}</li>{/each}</ul>
  {/if}
  {#if confirmed}<p role="status">{confirmed}</p>{/if}

  <div class="cols">
    <div class="form">
      <label for="ge-title">Title</label>
      <input id="ge-title" value={guide.title} oninput={(e) => setTitle(e.currentTarget.value)} />
      <label for="ge-slug">Address <span class="muted small">/guides/…, lowercase words and hyphens</span></label>
      <input id="ge-slug" bind:value={guide.slug} oninput={() => (slugTouched = true)} />
      <label for="ge-summary">What it fixes, in one sentence</label>
      <input id="ge-summary" bind:value={guide.summary} />
      <label for="ge-start">It starts at</label>
      <select id="ge-start" bind:value={guide.start}>
        {#each guide.steps as s (s.id)}<option value={s.id}>{titleOf(s.id)}</option>{/each}
      </select>

      <h4>Steps</h4>
      <ol class="steps">
        {#each guide.steps as s, i (s.id)}
          <li class="step" data-testid="step-{s.id}">
            <label for="st-{s.id}">What to do, or the yes/no question</label>
            <input id="st-{s.id}" bind:value={s.title} />
            <label for="sb-{s.id}">More words <span class="muted small">(if any)</span></label>
            <textarea id="sb-{s.id}" rows="2" bind:value={s.body}></textarea>
            <label for="sk-{s.id}">Then</label>
            <select id="sk-{s.id}" value={s.then.kind} onchange={(e) => setThen(i, e.currentTarget.value as Then['kind'])}>
              <option value="done">That's the end: this says what to do</option>
              <option value="next">On to another step</option>
              <option value="question">It's a question: yes and no lead on</option>
            </select>
            {#if s.then.kind === 'next'}
              {@const t = s.then}
              <label for="sn-{s.id}">Next</label>
              <select id="sn-{s.id}" bind:value={t.step}>
                {#each guide.steps.filter((x) => x.id !== s.id) as o (o.id)}<option value={o.id}>{titleOf(o.id)}</option>{/each}
              </select>
            {:else if s.then.kind === 'question'}
              {@const t = s.then}
              <label for="sy-{s.id}">Yes</label>
              <select id="sy-{s.id}" bind:value={t.yes}>
                {#each guide.steps as o (o.id)}<option value={o.id}>{titleOf(o.id)}</option>{/each}
              </select>
              <label for="sno-{s.id}">No</label>
              <select id="sno-{s.id}" bind:value={t.no}>
                {#each guide.steps as o (o.id)}<option value={o.id}>{titleOf(o.id)}</option>{/each}
              </select>
            {/if}
            <label for="si-{s.id}">Image <span class="muted small">PNG, JPEG or WebP{saved ? '' : ', once the guide is saved'}</span></label>
            {#if s.image && saved}
              <img src="/api/admin/guides/{encodeURIComponent(saved)}/images/{s.image}" alt={s.title} width="160" />
              <button type="button" class="link" onclick={() => (s.image = null)}>Take the image off</button>
            {/if}
            <input id="si-{s.id}" type="file" accept="image/png,image/jpeg,image/webp" disabled={!saved} onchange={(e) => addImage(i, e.currentTarget.files?.[0])} />
            {#each problemsOf(s.id) as p}<p class="problem small" role="alert">{p.problem}</p>{/each}
            {#if guide.steps.length > 1}
              <button type="button" class="link" onclick={() => remove(s.id)}>Remove this step</button>
            {/if}
          </li>
        {/each}
      </ol>
      <Button size="sm" onclick={() => (guide = addStep(guide))}>Add a step</Button>

      <div class="actions">
        <Button disabled={busy} onclick={() => save('draft')}>{guide.status === 'published' ? 'Save without publishing' : 'Save as a draft'}</Button>
        <Button variant="primary" disabled={busy} onclick={() => save('published')}>{guide.status === 'published' ? 'Publish the changes' : 'Publish'}</Button>
        {#if saved && guide.status === 'published'}
          <Button disabled={busy} onclick={unpublish}>Take it back to a draft</Button>
        {/if}
      </div>
    </div>

    <div class="preview" aria-label="Preview">
      <h4>As it will be drawn</h4>
      {#if preview}
        <GuideMap guide={preview} walk={begin(preview)} label="The flowchart of {guide.title || 'this guide'}" />
        <p class="muted small">Steps no answer reaches aren't drawn. An answer that leads nowhere yet ends the drawing there.</p>
      {:else}
        <p class="muted">Choose where it starts to see it drawn.</p>
      {/if}
    </div>
  </div>
</section>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: baseline;
  }
  h3 {
    margin: 0;
    font-size: 19px;
  }
  h4 {
    margin: 8px 0 0;
    font-size: 16px;
  }
  .cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 20px;
  }
  @media (max-width: 900px) {
    .cols {
      grid-template-columns: 1fr;
    }
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .steps {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin: 0;
    padding-left: 20px;
  }
  .step {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    border: 2px solid var(--pop-line);
    border-radius: 4px;
  }
  input,
  select,
  textarea {
    font: inherit;
    font-size: 16px;
    padding: 8px 10px;
    color: var(--pop-text);
    background: var(--pop-panel);
    border: 2px solid var(--pop-line);
    border-radius: 4px;
  }
  input:focus-visible,
  select:focus-visible,
  textarea:focus-visible {
    outline: 3px solid var(--pop-cream);
    outline-offset: 2px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 12px;
  }
  .preview {
    position: sticky;
    top: 12px;
    align-self: start;
  }
  .link {
    align-self: start;
    background: none;
    border: none;
    padding: 0;
    color: var(--pop-text);
    text-decoration: underline;
    cursor: pointer;
    font: inherit;
  }
  .muted {
    color: var(--pop-muted);
  }
  .small {
    font-size: 14px;
  }
  p {
    margin: 0;
  }
  .problem {
    padding: 10px 14px;
    background: var(--pop-coral);
    color: var(--pop-ink);
    border-radius: 4px;
  }
  .problems {
    margin: 0;
    color: var(--pop-text);
  }
</style>
