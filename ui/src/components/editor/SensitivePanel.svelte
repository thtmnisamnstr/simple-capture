<script lang="ts">
  import { onMount } from 'svelte';
  import { errorText } from '../../lib/api.ts';
  import { onEvent } from '../../lib/events.ts';
  import { isObject } from '../../lib/guards.ts';
  import { boxesFor, editor, firstSpan, formatTime, sensitiveLabel, type Clip, type Redaction, type RedactStyle, type Suggestion } from '../../lib/editor.ts';
  import EditorPanel from './EditorPanel.svelte';

  let {
    clips,
    onlook,
    onadd,
    onclose,
  }: {
    clips: Clip[];
    /** Goes to where a suggestion shows and marks it on the preview. */
    onlook: (s: Suggestion, tl: number) => void;
    onadd: (items: Redaction[]) => Promise<boolean>;
    onclose: () => void;
  } = $props();

  let found = $state<Suggestion[] | null>(null);
  let chosen = $state<boolean[]>([]);
  let fraction = $state(0);
  let looking = $state(false);
  let error = $state<string | null>(null);
  let style = $state<RedactStyle>('pixelate');
  let adding = $state(false);

  const shown = $derived((found ?? []).map((s, i) => ({ s, i, at: spanOf(s)?.[0] ?? 0 })).filter(({ s }) => spanOf(s)));
  const count = $derived(shown.filter(({ i }) => chosen[i]).length);

  function spanOf(s: Suggestion): [number, number] | null {
    const p = s.places.find((p) => firstSpan(clips, p));
    return p ? firstSpan(clips, p) : null;
  }

  async function look() {
    looking = true;
    error = null;
    fraction = 0;
    try {
      const all = await editor.sensitiveFind();
      if (gone) return;
      if (all === null) return onclose();
      found = all;
      chosen = all.map(() => true);
    } catch (e) {
      error = errorText(e);
    } finally {
      looking = false;
    }
  }

  /** Closing stops the search, whose late answer must not close the panel opened next. */
  let gone = false;
  onMount(() => {
    void look();
    const off = onEvent('sensitive-progress', isObject, (p) => (fraction = Number((p as { fraction?: number }).fraction ?? 0)));
    return () => {
      gone = true;
      off();
      if (looking) void editor.sensitiveStop();
    };
  });

  function show(s: Suggestion) {
    const place = s.places.find((p) => firstSpan(clips, p));
    const span = place && firstSpan(clips, place);
    if (place && span) onlook({ ...s, places: [place] }, Math.round((span[0] + span[1]) / 2));
  }

  async function add() {
    if (!count) return;
    adding = true;
    const ok = await onadd(boxesFor(shown.filter(({ i }) => chosen[i]).map(({ s }) => s), style));
    adding = false;
    if (ok) onclose();
  }
</script>

<EditorPanel title="Find Text to Hide" stage={looking} {onclose}>
  {#if looking}
    <div class="bar" role="progressbar" aria-label="Looking" aria-valuenow={Math.round(fraction * 100)}><span style:width="{fraction * 100}%"></span></div>
    <p class="caption" role="status">
      {fraction === 0 ? 'Getting ready. The first time takes a minute.' : 'Looking for email addresses, card numbers, access keys and passwords.'}
    </p>
  {:else if shown.length}
    <ul>
      {#each shown as { s, i, at } (i)}
        <li>
          <input type="checkbox" bind:checked={chosen[i]} aria-label="Hide {s.text}" />
          <button class="plain what" title="Show it on the preview" onclick={() => show(s)}>
            <span class="ell">{s.text}</span>
            <span class="caption muted">{sensitiveLabel(s.kind)} · {formatTime(at)}{s.places.length > 1 ? ` · ${s.places.length} places` : ''}</span>
          </button>
        </li>
      {/each}
    </ul>
    <p class="caption" role="status">These are suggestions. Something may be missing, so watch the video before you share it.</p>
    <div>
      <span class="segmented" role="radiogroup" aria-label="Look">
        <button role="radio" aria-checked={style === 'pixelate'} onclick={() => (style = 'pixelate')}>Blur</button>
        <button role="radio" aria-checked={style === 'black'} onclick={() => (style = 'black')}>Black</button>
      </span>
    </div>
  {:else if found}
    <p class="caption" role="status">Found no email addresses, card numbers, access keys or passwords. That doesn’t mean there are none, so watch the video before you share it.</p>
  {/if}
  {#if error}<p class="caption err" role="alert">{error}</p>{/if}
  <div class="actions">
    <button onclick={onclose}>{found && !shown.length ? 'Done' : 'Cancel'}</button>
    {#if shown.length}
      <button class="primary" disabled={!count || adding} onclick={add}>Hide {count === shown.length ? 'All' : count}</button>
    {/if}
  </div>
</EditorPanel>

<style>
  .bar {
    height: 4px;
    border-radius: 2px;
    background: var(--separator);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  ul {
    max-height: 260px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .what {
    flex: 1;
    min-width: 0;
    height: auto;
    padding: 4px 6px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
  }
  .ell {
    max-width: 100%;
  }
</style>
