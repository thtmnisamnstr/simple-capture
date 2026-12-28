<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import { soundLen, type DocUpdate, type EditOp, type Sound } from '../../lib/editor.ts';
  import { captionsText, heardAt, overrunText, speechApi, wordsIn, type Speech, type SpeechStatus } from '../../lib/speech.ts';

  let {
    sound,
    speech,
    playhead,
    total,
    revision,
    onedit,
    onseek,
    onchangetext,
    onupdate,
  }: {
    sound: Sound;
    speech: Speech;
    playhead: number;
    total: number;
    revision: number;
    onedit: (op: EditOp) => void;
    onseek: (tl: number) => void;
    onchangetext: () => void;
    onupdate: (u: DocUpdate) => void;
  } = $props();

  let chosen = $state<number | null>(null);
  let status = $state<SpeechStatus | null>(null);
  let error = $state<string | null>(null);

  const words = $derived(wordsIn(speech, sound));
  const word = $derived(chosen === null ? null : (words[chosen] ?? null));
  const over = $derived(overrunText(sound.start_tl_ns + soundLen(sound), total));
  const spoken = $derived(words.findIndex((w) => playhead >= heardAt(sound, w.start_ns) && playhead < heardAt(sound, w.end_ns)));

  $effect(() => {
    void sound.id;
    chosen = null;
  });
  $effect(() => {
    void revision;
    void speechApi
      .status()
      .then((s) => (status = s))
      .catch(() => {});
  });

  async function captions(work: Promise<DocUpdate>) {
    error = null;
    try {
      onupdate(await work);
    } catch (e) {
      error = errorText(e);
    }
  }
</script>

<div class="words" role="group" aria-label="What is said">
  {#each words as w, i (w.start_ns)}
    <button class={['word', { spoken: i === spoken }]} aria-pressed={chosen === i} onclick={() => (chosen = chosen === i ? null : i)}>{w.text}</button>
  {/each}
</div>
<div class="actions">
  <button
    disabled={!word}
    title={word ? 'Moves it so that this word is heard at the playhead. What comes before it stays before it.' : 'Choose a word first'}
    onclick={() => word && onedit({ op: 'sync_sound', id: sound.id, src_ns: word.cut_ns, at_tl_ns: playhead })}>{word ? `Say “${word.text}” at Playhead` : 'Say a Word at Playhead'}</button
  >
  <button disabled={!word} onclick={() => word && onseek(heardAt(sound, word.start_ns))}>Go to Word</button>
  <button title="Makes it faster or slower, so that it ends at the playhead" disabled={playhead <= sound.start_tl_ns} onclick={() => onedit({ op: 'fit_sound', id: sound.id, end_tl_ns: playhead })}>End at Playhead</button>
  <button onclick={onchangetext}>Change Text or Voice…</button>
</div>
{#if over}<p class="caption">{over}</p>{/if}
{#if status && status.words > 0}
  <p class="caption muted">{captionsText(status)}</p>
  <div class="actions">
    {#if status.count === 0 || status.stale}
      <button onclick={() => void captions(speechApi.caption())}>{status.count ? 'Update Captions' : 'Make Captions'}</button>
    {/if}
    {#if status.count > 0}<button onclick={() => void captions(speechApi.uncaption())}>Remove Captions</button>{/if}
  </div>
{/if}
{#if error}<p class="err" role="alert">{error}</p>{/if}

<style>
  .words {
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    padding: 6px;
    border-radius: 8px;
    background: var(--fill);
  }
  .word {
    padding: 1px 4px;
    height: auto;
    border-radius: 4px;
    background: none;
    box-shadow: none;
    font-size: 13px;
  }
  .word.spoken {
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .word[aria-pressed='true'] {
    background: var(--accent);
    color: #fff;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  p {
    margin: 0;
  }
  .err {
    color: var(--red);
  }
</style>
