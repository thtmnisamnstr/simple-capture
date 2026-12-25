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

  let {
    revision,
    onupdate,
    onclose,
  }: {
    revision: number;
    onupdate: (u: DocUpdate) => void;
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

  let acting = false;

  const busy = $derived(step !== null);
  const available = $derived(status?.available !== false && supported);
  const hasSound = $derived(!!status?.track);
  const count = $derived(status?.count ?? 0);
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
    return () => offs.forEach((off) => off());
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
      error = captionsError(e, locale);
    } finally {
      acting = false;
      step = null;
      fraction = null;
      await refreshStatus();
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

  function onkeydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === 'Escape') onclose();
  }
</script>

<div class="panel" role="dialog" aria-label={CAPTIONS} tabindex="-1" {onkeydown}>
  <header>
    <h2>{CAPTIONS}</h2>
    <button class="plain close" aria-label="Close" onclick={onclose}>✕</button>
  </header>
  <p class="caption muted about">{ABOUT}</p>
  {#if !available}
    <p class="notice" role="status">{UNSUPPORTED}</p>
  {:else if status && !hasSound}
    <p class="notice" role="status">{NO_SOUND}</p>
  {:else}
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
      <p class="notice">{modelMissing(locale)}</p>
      <div class="actions start">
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
      <p class="notice">{CHANGED_CLIPS}</p>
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
  {#if available && hasSound}
    <div class="actions">
      {#if count > 0}<button onclick={remove} disabled={busy}>{REMOVE}</button>{/if}
      <span class="spacer"></span>
      {#if status?.regenerate}
        <button class="primary" onclick={again} disabled={!canRegenerate} title="Places the captions through the clips as they are now">{REGENERATE}</button>
      {/if}
      <button class={{ primary: !status?.regenerate }} onclick={generate} disabled={!canGenerate} title={count > 0 ? 'Replaces the current captions' : ''}>{count > 0 ? GENERATE_AGAIN : GENERATE}</button>
    </div>
  {/if}
</div>

<style>
  .panel {
    position: absolute;
    right: 12px;
    bottom: calc(100% + 6px);
    width: 360px;
    padding: 10px 12px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--window);
    border-radius: 10px;
    box-shadow: var(--shadow-pop);
    z-index: 20;
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h2 {
    margin: 0;
    font-size: 13px;
  }
  .close {
    min-height: 18px;
    padding: 0 4px;
  }
  .about,
  .notice {
    margin: 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .row label {
    width: 84px;
    flex: none;
  }
  .row select {
    flex: 1;
    min-width: 0;
  }
  .summary {
    margin: 0;
    min-height: 2.6em;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  progress {
    width: 90px;
  }
  .err {
    color: var(--red, #d93025);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .actions.start {
    justify-content: flex-start;
  }
  .spacer {
    flex: 1;
  }
</style>
