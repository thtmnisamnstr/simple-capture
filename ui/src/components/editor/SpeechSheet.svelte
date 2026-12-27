<script lang="ts">
  import { untrack } from 'svelte';
  import { errorText } from '../../lib/api.ts';
  import { scUrl } from '../../lib/format.ts';
  import { remember, remembered } from '../../lib/remembered.ts';
  import { NOT_BUILT, SPEED, cleanAsked, emptyAsked, leftOutText, lookText, speechApi, type Asked, type Look, type Voice } from '../../lib/speech.ts';
  import Icon from '../Icon.svelte';
  import Modal from '../Modal.svelte';

  let {
    draft,
    changing,
    markers,
    onadd,
    onclose,
  }: {
    draft: Asked | null;
    changing: boolean;
    /** How many markers there are from the playhead on. */
    markers: number;
    onadd: (asked: Asked, how: { at_markers: boolean; captions: boolean }) => void;
    /** With what was typed, to start from the next time. */
    onclose: (asked: Asked) => void;
  } = $props();

  const LOOK_AFTER_MS = 250;
  const VOICE = 'speech-voice';
  const PACE = 'speech-speed';

  let asked = $state<Asked>(untrack(() => $state.snapshot(draft)) ?? emptyAsked(remembered(VOICE) ?? undefined, Number(remembered(PACE)) || 1));
  let voices = $state<Voice[]>([]);
  let ready = $state(true);
  let look = $state<Look | null>(null);
  let atMarkers = $state(false);
  let captions = $state(false);
  let error = $state<string | null>(null);
  let now = $state<number | null>(null);
  let making = $state(false);
  const listening = $derived(now !== null);

  const said = $derived(new Set(asked.say_as.map((w) => w.word.toLowerCase())));
  const unsure = $derived((look?.guessed ?? []).filter((w) => !said.has(w.toLowerCase())));
  const canAdd = $derived(ready && !!look?.lines.length);

  let sound: AudioContext | null = null;
  let source: AudioBufferSourceNode | null = null;
  let run = 0;
  let gone = false;
  /** Adding needs the voice, and closes it itself. */
  let handedOver = false;

  $effect(() => {
    void speechApi
      .voices()
      .then((v) => {
        ({ ready, voices } = v);
        if (!voices.some((x) => x.id === asked.voice) && voices.length) asked.voice = voices[0].id;
      })
      .catch((e) => (error = errorText(e)));
    return () => {
      gone = true;
      quiet();
      void sound?.close();
      if (!handedOver) void speechApi.close();
    };
  });

  $effect(() => {
    const a = cleanAsked($state.snapshot(asked));
    untrack(() => {
      if (listening) stop();
    });
    const timer = setTimeout(() => {
      void speechApi
        .look(a)
        .then((l) => {
          look = l;
          error = null;
        })
        .catch((e) => (error = errorText(e)));
    }, LOOK_AFTER_MS);
    return () => clearTimeout(timer);
  });

  function quiet() {
    run += 1;
    source?.stop();
    source = null;
  }

  function stop() {
    quiet();
    now = null;
    making = false;
    void speechApi.stop();
  }

  async function heard(a: Asked, line: number, ctx: AudioContext): Promise<AudioBuffer | null> {
    const n = await speechApi.listen(a, line);
    if (n === null) return null;
    const r = await fetch(`${scUrl('speech')}/${n}.wav`);
    if (!r.ok) throw new Error('This sentence can’t be played.');
    return ctx.decodeAudioData(await r.arrayBuffer());
  }

  /** One sentence after another; the next is made while one plays. */
  async function listen(from = 0) {
    if (listening) return stop();
    const a = cleanAsked($state.snapshot(asked));
    const mine = ++run;
    error = null;
    now = from;
    making = true;
    try {
      const fresh = await speechApi.look(a);
      look = fresh;
      const ctx = (sound ??= new AudioContext());
      let next: Promise<AudioBuffer | null> | null = null;
      for (let i = from; i < fresh.lines.length; i++) {
        const buffer: AudioBuffer | null = await (next ?? heard(a, i, ctx));
        if (!buffer || mine !== run || gone) return;
        [now, making] = [i, false];
        const node = ctx.createBufferSource();
        node.buffer = buffer;
        node.connect(ctx.destination);
        const over = new Promise((done) => (node.onended = done));
        source = node;
        node.start();
        next = i + 1 < fresh.lines.length ? heard(a, i + 1, ctx) : null;
        next?.catch(() => {});
        await over;
        if (mine !== run || gone) return;
        if (next) await new Promise((done) => setTimeout(done, fresh.lines[i].ends_paragraph ? 700 : 300));
        if (mine !== run || gone) return;
        making = !!next;
      }
      if (mine === run) now = null;
    } catch (e) {
      if (mine !== run || gone) return;
      now = null;
      making = false;
      error = errorText(e);
    }
  }

  function add() {
    if (!canAdd) return;
    const a = cleanAsked($state.snapshot(asked));
    remember(VOICE, a.voice);
    remember(PACE, String(a.speed));
    handedOver = true;
    onadd(a, { at_markers: atMarkers && markers > 0 && !changing, captions });
  }

  const title = $derived(changing ? 'Change the Speech' : 'Text to Speech');
  const accents = [
    ['american', 'American'],
    ['british', 'British'],
  ] as const;
</script>

<Modal kind="sheet" label={title} width={560} onclose={() => onclose(cleanAsked($state.snapshot(asked)))}>
  <h1>{title}</h1>
  <div class="body">
    {#if !ready}<p role="status">{NOT_BUILT}</p>{/if}
    <textarea rows="8" bind:value={asked.text} placeholder="Type what to say, in English. Each sentence gets a place of its own on the timeline. An empty line makes a longer pause." aria-label="Text to say" spellcheck="true"></textarea>
    <p class="caption muted tnum" role="status">
      {#if now !== null && look?.lines[now]}
        {making ? 'Making' : 'Playing'} sentence {now + 1} of {look.lines.length}: “{look.lines[now].text}”
      {:else if look}
        {lookText(look)}
      {:else}
        &nbsp;
      {/if}
    </p>
    <div class="group">
      <div class="grow">
        <label class="glabel" for="speech-voice">Voice</label>
        <span class="gcontrol">
          <select id="speech-voice" bind:value={asked.voice}>
            {#each accents as [id, name] (id)}
              <optgroup label={name}>
                {#each voices.filter((v) => v.accent === id) as v (v.id)}
                  <option value={v.id}>{v.name} ({v.woman ? 'woman' : 'man'})</option>
                {/each}
              </optgroup>
            {/each}
          </select>
        </span>
      </div>
      <div class="grow">
        <span class="glabel">Speed</span>
        <span class="gcontrol">
          <input type="range" min={SPEED.min} max={SPEED.max} step={SPEED.step} bind:value={asked.speed} aria-label="Speed" ondblclick={() => (asked.speed = 1)} />
          <span class="num tnum">{asked.speed.toFixed(2)}×</span>
        </span>
      </div>
      {#if !changing && markers > 0}
        <div class="grow">
          <span class="glabel">Start each sentence at a marker</span>
          <span class="gcontrol"><input type="checkbox" class="switch" aria-label="Start each sentence at a marker" bind:checked={atMarkers} /></span>
        </div>
      {/if}
      {#if !changing}
        <div class="grow">
          <span class="glabel">Make captions from the text</span>
          <span class="gcontrol"><input type="checkbox" class="switch" aria-label="Make captions from the text" bind:checked={captions} /></span>
        </div>
      {/if}
    </div>
    <div class="words">
      {#if unsure.length}
        <p class="caption muted">Not in the dictionary, so listen first. Click one to write it the way it sounds:</p>
        <div class="chips">
          {#each unsure as w (w)}
            <button onclick={() => asked.say_as.push({ word: w, say: '' })}>{w}</button>
          {/each}
        </div>
      {/if}
      {#if look?.left_out.length}<p class="caption">{leftOutText(look.left_out)}</p>{/if}
      {#each asked.say_as as w, i (i)}
        <div class="own">
          <input type="text" bind:value={w.word} placeholder="Word" aria-label="Word" />
          <span class="muted">is said</span>
          <input type="text" bind:value={w.say} placeholder="the way it sounds" aria-label={w.word ? `How ${w.word} is said` : 'How it is said'} />
          <button class="plain icon" aria-label="Remove" onclick={() => asked.say_as.splice(i, 1)}><Icon name="trash" size={12} /></button>
        </div>
      {/each}
      <button class="link" onclick={() => asked.say_as.push({ word: '', say: '' })}>Say a word another way…</button>
    </div>
    {#if error}<p class="err" role="alert">{error}</p>{/if}
  </div>
  <footer>
    <button onclick={() => void listen()} disabled={!canAdd}><Icon name={listening ? 'pause' : 'play'} size={12} /> {listening ? 'Stop' : 'Listen'}</button>
    <span class="spacer"></span>
    <button onclick={() => onclose(cleanAsked($state.snapshot(asked)))}>Cancel</button>
    <button class="primary" disabled={!canAdd} onclick={add}>{changing ? 'Change' : 'Add at Playhead'}</button>
  </footer>
</Modal>

<style>
  h1 {
    margin: 14px 16px 8px;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    max-height: 66vh;
    padding: 2px 16px;
    overflow-y: auto;
  }
  p {
    margin: 0;
  }
  textarea {
    flex: none;
    width: 100%;
    resize: vertical;
    min-height: 96px;
    padding: 8px 10px;
    border: none;
    border-radius: 6px;
    background: var(--field);
    box-shadow: var(--field-edge);
    font: inherit;
    line-height: 1.45;
    -webkit-user-select: text;
    user-select: text;
  }
  textarea:focus {
    outline: none;
    box-shadow: var(--field-edge), var(--focus-ring);
  }
  .caption {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .group {
    flex: none;
  }
  .gcontrol input[type='range'] {
    width: 160px;
  }
  .num {
    min-width: 42px;
    text-align: right;
    color: var(--label-2);
    font-size: 11px;
  }
  .words {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .own {
    display: grid;
    grid-template-columns: 1fr auto 1fr auto;
    align-items: center;
    gap: 8px;
    width: 100%;
  }
  .err {
    color: var(--red);
  }
  footer {
    display: flex;
    gap: 8px;
    padding: 14px 16px;
  }
  .spacer {
    flex: 1;
  }
</style>
