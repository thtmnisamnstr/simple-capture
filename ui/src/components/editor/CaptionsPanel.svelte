<script lang="ts">
  import { untrack } from 'svelte';
  import { onEvent } from '../../lib/events.ts';
  import { isObject } from '../../lib/guards.ts';
  import type { DocUpdate } from '../../lib/editor.ts';
  import {
    ABOUT,
    AUTO,
    CAPTIONS,
    CHANGED_CLIPS,
    DOWNLOAD,
    GENERATE,
    GENERATE_AGAIN,
    NO_SOUND,
    REGENERATE,
    REMOVE,
    UNSUPPORTED,
    captionsApi,
    captionsError,
    defaultLocale,
    generateAndApply,
    languageName,
    madeText,
    modelMissing,
    regenerate,
    removedText,
    stageText,
    summaryText,
    type CaptionsLocale,
    type CaptionsProgress,
    type CaptionsStatus,
  } from '../../lib/captions.ts';
  import { CAPTION_LOOKS, lookCss } from '../../lib/looks.ts';
  import { captionsText, speechApi } from '../../lib/speech.ts';
  import { hostOs } from '../../lib/format.ts';
  import EditorPanel from './EditorPanel.svelte';

  let {
    revision,
    look,
    onlook,
    onupdate,
    onfailed,
    onclose,
  }: {
    revision: number;
    /** The look the captions have, `own` for one taken from a caption. */
    look: string;
    onlook: (id: string) => Promise<void>;
    onupdate: (u: DocUpdate) => void;
    /** What went wrong with work this panel started and did not stay open for. */
    onfailed: (text: string) => void;
    onclose: () => void;
  } = $props();

  let status = $state<CaptionsStatus | null>(null);
  let supported = $state(true);
  let languages = $state<CaptionsLocale[]>([]);
  let locale = $state('');
  let auto = $state<string | null>(null);
  let step = $state<string | null>('checking');
  let fraction = $state<number | null>(null);
  let error = $state<string | null>(null);
  let last = $state<string | null>(null);

  /** Other systems only caption the text of speech. */
  const recognizes = hostOs() === 'macos';
  let acting = false;
  let gone = false;

  const busy = $derived(step !== null);
  const available = $derived(recognizes && status?.available !== false && supported);
  const hasSound = $derived(!!status?.track);
  const count = $derived(status?.count ?? 0);
  const spoken = $derived(status?.speech?.words ? status.speech : null);
  const recognized = $derived(count - (spoken?.count ?? 0));
  const installed = $derived(languages.find((l) => l.id === locale)?.installed ?? false);
  const listed = $derived(languages.some((l) => l.id === locale));
  const canGenerate = $derived(available && hasSound && installed && !busy && !!locale);
  const canRegenerate = $derived(!busy && hasSound && !!locale && (!!status?.cached?.includes(locale) || canGenerate));

  async function refreshStatus() {
    try {
      status = await captionsApi.status();
    } catch (e) {
      error = captionsError(e, locale);
    }
  }

  async function refreshLanguages() {
    const l = await captionsApi.locales();
    supported = l.available !== false && l.supported !== false;
    languages = l.locales ?? [];
    auto = l.auto ?? null;
  }

  async function load() {
    step = 'checking';
    try {
      await refreshStatus();
      if (status?.available !== false) await refreshLanguages();
      if (!locale) locale = defaultLocale(status?.captions?.locale, languages.map((l) => l.id));
    } catch (e) {
      error = captionsError(e, locale);
    } finally {
      step = status?.busy ? stageText({ stage: 'recognizing' }) : null;
    }
  }

  $effect(() => {
    untrack(() => void load());
    const offs = [
      onEvent('captions-progress', isObject, (p) => {
        const v = p as unknown as CaptionsProgress;
        step = stageText(v);
        fraction = v.stage === 'downloading' ? (v.fraction ?? 0) : null;
      }),
      onEvent('captions-ready', isObject, () => ended()),
      onEvent('captions-auto', isObject, (c) => {
        if (c.state !== 'making') ended();
      }),
    ];
    return () => {
      gone = true;
      offs.forEach((off) => off());
    };
  });

  $effect(() => {
    void revision;
    if (!busy) void refreshStatus();
  });

  /** Something this panel only watched has ended. */
  function ended() {
    fraction = null;
    if (acting) return;
    step = null;
    void refreshStatus();
  }

  async function act(first: string, work: () => Promise<string | null>) {
    error = null;
    acting = true;
    step = first;
    try {
      const said = await work();
      if (said) last = said;
    } catch (e) {
      const text = captionsError(e, locale);
      if (gone) onfailed(text);
      else error = text;
    } finally {
      acting = false;
      step = null;
      fraction = null;
      if (!gone) await refreshStatus();
    }
  }

  function download() {
    void act(stageText({ stage: 'downloading', fraction: 0 }), async () => {
      await captionsApi.download(locale);
      await refreshLanguages();
      return null;
    });
  }

  function generate() {
    if (!canGenerate) return;
    void act(stageText({ stage: 'reading' }), async () => {
      const r = await generateAndApply(locale);
      onupdate(r);
      return madeText(r.count);
    });
  }

  function again() {
    if (!canRegenerate || !status) return;
    const st = status;
    void act(stageText('placing'), async () => {
      const r = await regenerate(locale, st);
      onupdate(r);
      return madeText(r.count);
    });
  }

  function fromSpeech() {
    if (busy) return;
    void act(stageText('placing'), async () => {
      const r = await speechApi.caption();
      onupdate(r);
      return madeText(r.count);
    });
  }

  function remove() {
    if (busy || count === 0) return;
    void act(stageText('removing'), async () => {
      const r = await captionsApi.remove();
      onupdate(r);
      return removedText(r.removed);
    });
  }

  async function setAuto(on: boolean) {
    const before = auto;
    auto = on ? locale : null;
    try {
      await captionsApi.auto(auto);
    } catch (e) {
      auto = before;
      error = captionsError(e, locale);
    }
  }
</script>

<EditorPanel title={CAPTIONS} width={360} stage={busy} {onclose}>
  {#if spoken}
    <div class="row">
      <span class="caption muted">{captionsText(spoken)}</span>
      {#if !spoken.count || spoken.stale}<button onclick={fromSpeech} disabled={busy}>{spoken.count ? 'Update from the Text' : 'Make from the Text'}</button>{/if}
    </div>
  {/if}
  {#if recognizes}
    <p class="caption muted">{ABOUT}</p>
    {#if !available}
      <p role="status">{UNSUPPORTED}</p>
    {:else if status && !hasSound}
      <p role="status">{NO_SOUND}</p>
    {/if}
  {/if}
  {#if available && (!status || hasSound)}
    <div class="row">
      <label for="captions-language">Language</label>
      <select id="captions-language" bind:value={locale} disabled={busy || !languages.length} onchange={() => (error = null)}>
        {#if !listed && locale}<option value={locale}>{languageName(locale)}</option>{/if}
        {#each languages as l (l.id)}
          <option value={l.id}>{languageName(l.id)}{l.installed ? ' (on this Mac)' : ''}</option>
        {/each}
      </select>
    </div>
    {#if listed && !installed}
      <p>{modelMissing(locale)}</p>
      <div class="actions" style:justify-content="flex-start">
        <button onclick={download} disabled={busy}>{DOWNLOAD}</button>
      </div>
    {/if}
    {#if installed || auto === locale}
      <label class="check">
        <input type="checkbox" checked={auto === locale} onchange={(e) => void setAuto(e.currentTarget.checked)} />
        {AUTO} in {languageName(locale)}
      </label>
    {/if}
    {#if status?.regenerate}
      <p>{CHANGED_CLIPS}</p>
    {/if}
  {/if}
  <p class="caption summary tnum" role="status" aria-live="polite">
    {#if error}
      <span class="err">{error}</span>
    {:else if step}
      {step}{#if fraction !== null}<progress max="1" value={fraction}></progress>{/if}
    {:else}
      {summaryText(count, last)}
    {/if}
  </p>
  {#if count > 0}
    <div class="looks" role="radiogroup" aria-label="Look of the captions">
      {#each CAPTION_LOOKS as l (l.id)}
        {const css = $derived(lookCss(l.style, 13))}
        <button role="radio" class="look" aria-checked={look === l.id} disabled={busy} title={l.name} onclick={() => void onlook(l.id)}>
          <span class="sample" style={css.text}>{#if l.style.spoken?.kind === 'alone'}word{:else}Say <span style={css.word}>it</span>{/if}</span>
          <span class="name">{l.name}</span>
        </button>
      {/each}
    </div>
    <p class="caption muted">{look === 'own' ? 'Every caption has the style of one you changed.' : 'To make your own, select a caption, change it under Text and use it for all captions.'}</p>
  {/if}
  {#if (available && hasSound) || count > 0}
    <div class="actions">
      {#if count > 0}<button onclick={remove} disabled={busy}>{REMOVE}</button>{/if}
      <span class="spacer"></span>
      {#if available && hasSound}
        {#if status?.regenerate}
          <button class="primary" onclick={again} disabled={!canRegenerate} title="Places the captions through the clips as they are now">{REGENERATE}</button>
        {/if}
        <button class={{ primary: !status?.regenerate }} onclick={generate} disabled={!canGenerate} title={recognized > 0 ? 'Replaces the captions it made before' : ''}>{recognized > 0 ? GENERATE_AGAIN : GENERATE}</button>
      {/if}
    </div>
  {/if}
</EditorPanel>

<style>
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .summary {
    min-height: 2.6em;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  progress {
    width: 90px;
  }
  .spacer {
    flex: 1;
  }
  .looks {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }
  .look {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 2px;
    padding: 0;
    min-width: 0;
    background: none;
    box-shadow: none;
  }
  .sample {
    display: grid;
    grid-auto-flow: column;
    justify-content: center;
    align-items: center;
    column-gap: 4px;
    height: 34px;
    border-radius: 6px;
    background-color: #3a4250;
    overflow: hidden;
    white-space: nowrap;
  }
  .look[aria-checked='true'] .sample {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .name {
    font-size: 10px;
    text-align: center;
  }
</style>
