<script lang="ts">
  import { untrack } from 'svelte';
  import { onEvent } from '../lib/events.ts';
  import { isObject } from '../lib/guards.ts';
  import { AUTO, AUTO_ABOUT, captionsApi, captionsError, languageName, stageText, type CaptionsLocale, type CaptionsProgress } from '../lib/captions.ts';

  let { value, onchange }: { value: string | null; onchange: (locale: string | null) => void } = $props();

  let languages = $state<CaptionsLocale[]>([]);
  let shown = $state(false);
  let picked = $state(untrack(() => value ?? ''));
  let step = $state<string | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    if (step === null) picked = value ?? '';
  });

  async function load() {
    const l = await captionsApi.locales();
    shown = l.available !== false && l.supported !== false;
    languages = l.locales ?? [];
  }

  $effect(() => {
    untrack(() => void load().catch(() => (shown = false)));
    return onEvent('captions-progress', isObject, (p) => {
      if (step !== null) step = stageText(p as unknown as CaptionsProgress);
    });
  });

  async function pick(locale: string) {
    error = null;
    picked = locale;
    if (locale && !languages.find((l) => l.id === locale)?.installed) {
      step = stageText({ stage: 'downloading', fraction: 0 });
      try {
        await captionsApi.download(locale);
        await load();
      } catch (e) {
        error = captionsError(e, locale);
        picked = value ?? '';
        step = null;
        return;
      }
      step = null;
    }
    onchange(locale || null);
  }
</script>

{#if shown}
  <div class="group">
    <div class="grow">
      <label class="glabel" for="auto-captions">{AUTO}</label>
      <div class="gcontrol">
        <select id="auto-captions" value={picked} disabled={step !== null} onchange={(e) => void pick(e.currentTarget.value)}>
          <option value="">Off</option>
          {#each languages as l (l.id)}
            <option value={l.id}>{languageName(l.id)}{l.installed ? '' : ' (download from Apple)'}</option>
          {/each}
        </select>
      </div>
    </div>
  </div>
  <p class="caption note" role="status">{error ?? step ?? AUTO_ABOUT}</p>
{/if}
