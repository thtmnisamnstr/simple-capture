<script lang="ts">
  import { errorText } from '../lib/api.ts';
  import { onEvent } from '../lib/events.ts';
  import { isObject, isRecordingState } from '../lib/guards.ts';
  import { hostOs } from '../lib/format.ts';
  import { LINE_HEIGHT, notesApi, rollTo, type Notes } from '../lib/notes.ts';
  import Icon from '../components/Icon.svelte';

  let notes = $state<Notes | null>(null);
  let rolling = $state(false);
  let error = $state<string | null>(null);
  let box: HTMLTextAreaElement | undefined = $state();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let recording = false;

  notesApi
    .get()
    .then((n) => (notes = n))
    .catch((e) => (error = errorText(e)));

  function save() {
    clearTimeout(timer);
    timer = undefined;
    if (notes) notesApi.save($state.snapshot(notes)).then(() => (error = null), (e) => (error = errorText(e)));
  }

  function changed() {
    clearTimeout(timer);
    timer = setTimeout(save, 600);
  }

  function toggleRoll() {
    const end = box && box.scrollTop + box.clientHeight >= box.scrollHeight - 2;
    if (!rolling && end && box) box.scrollTop = 0;
    rolling = !rolling;
  }

  $effect(() => {
    if (!rolling || !box) return;
    const el = box;
    let at = el.scrollTop;
    let last = performance.now();
    let frame = 0;
    const step = (now: number) => {
      if (notes) at = rollTo(at, el.scrollTop, now - last, notes);
      last = now;
      el.scrollTop = at;
      if (el.scrollTop + el.clientHeight >= el.scrollHeight - 1) {
        rolling = false;
        return;
      }
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  });

  $effect(() => {
    const offs = [
      onEvent('recording-state', isRecordingState, (s) => {
        const now = s.state === 'recording' || s.state === 'switching';
        if (now === recording) return;
        recording = now;
        if (!notes?.follow_recording) return;
        if (now && box) box.scrollTop = 0;
        rolling = now;
      }),
      onEvent('recording-paused', isObject, (p) => {
        if (recording && notes?.follow_recording) rolling = p.paused !== true;
      }),
    ];
    const flush = () => timer !== undefined && save();
    window.addEventListener('blur', flush);
    return () => {
      offs.forEach((off) => off());
      window.removeEventListener('blur', flush);
      flush();
    };
  });
</script>

{#if notes}
  <div class="notes">
    <textarea
      bind:this={box}
      bind:value={notes.text}
      oninput={changed}
      aria-label="Speaker notes"
      placeholder="Write or paste what you want to say."
      spellcheck="false"
      style:font-size="{notes.font_px}px"
      style:line-height={LINE_HEIGHT}
    ></textarea>
    {#if hostOs() === 'linux'}
      <p class="warn" role="note">This window shows up in a recording of the screen it's on.</p>
    {/if}
    {#if error}<p class="warn" role="alert">{error}</p>{/if}
    <div class="controls">
      <button class="hud" onclick={toggleRoll} aria-pressed={rolling} title={rolling ? 'Stop scrolling' : 'Scroll by itself'}>
        <Icon name={rolling ? 'pause' : 'play'} size={12} />{rolling ? 'Pause' : 'Scroll'}
      </button>
      <label title="How fast the notes scroll">
        <span>Speed</span>
        <input type="range" min="5" max="60" step="1" bind:value={notes.lines_per_min} oninput={changed} aria-valuetext="{notes.lines_per_min} lines a minute" />
      </label>
      <label title="How large the notes are">
        <span>Size</span>
        <input type="range" min="14" max="60" step="1" bind:value={notes.font_px} oninput={changed} aria-valuetext="{notes.font_px} points" />
      </label>
      <label class="follow">
        <input type="checkbox" bind:checked={notes.follow_recording} onchange={changed} />
        <span>Start with the recording</span>
      </label>
    </div>
  </div>
{/if}

<style>
  :global(body:has(.notes)) {
    overflow: hidden;
    background: #161618;
  }
  .notes {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: #161618;
    color: rgba(255, 255, 255, 0.95);
  }
  textarea {
    flex: 1;
    min-height: 0;
    resize: none;
    border: 0;
    outline: 0;
    padding: 12px 18px 40vh;
    background: transparent;
    color: inherit;
    font-family: inherit;
    font-weight: 500;
  }
  textarea::placeholder {
    color: rgba(255, 255, 255, 0.4);
  }
  .controls {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 14px;
    padding: 8px 12px;
    border-top: 0.5px solid rgba(255, 255, 255, 0.14);
    font-size: 11px;
    color: rgba(255, 255, 255, 0.75);
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  label input[type='range'] {
    width: 84px;
  }
  .hud {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-width: 78px;
    border: 0;
    border-radius: 6px;
    padding: 4px 10px;
    background: rgba(255, 255, 255, 0.14);
    color: #fff;
    font-size: 12px;
  }
  .hud:hover {
    background: rgba(255, 255, 255, 0.22);
  }
  .warn {
    margin: 0;
    padding: 4px 18px;
    font-size: 11px;
    color: #ffd60a;
  }
</style>
