<script lang="ts">
  import { api, errorText } from '../../lib/api.ts';
  import { editor, formatTime } from '../../lib/editor.ts';
  import { onEvent } from '../../lib/events.ts';
  import { isObject } from '../../lib/guards.ts';
  import type { CaptureDevice } from '../../lib/types.ts';
  import EditorPanel from './EditorPanel.svelte';

  let {
    voice = false,
    playhead,
    onbusy,
    onadded,
    onkept,
    onclose,
  }: {
    voice?: boolean;
    playhead: number;
    onbusy: (busy: boolean) => void;
    onadded: () => void;
    onkept: () => void;
    onclose: () => void;
  } = $props();

  type Phase = 'setup' | 'starting' | 'countdown' | 'recording' | 'saving';
  let phase = $state<Phase>('setup');
  let cameras = $state<CaptureDevice[]>([]);
  let mics = $state<CaptureDevice[]>([]);
  let camera = $state('');
  let mic = $state('');
  let sound = $state(false);
  let count = $state(3);
  let at = $state(0);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let canceling = $state(false);
  let attempt = 0;

  $effect(() => {
    onbusy(phase !== 'setup');
    return () => onbusy(false);
  });

  $effect(() => () => {
    attempt += 1;
    canceling = true;
  });

  $effect(() => {
    void (async () => {
      try {
        const [d, s] = await Promise.all([api.listDevices(), api.getSettings()]);
        cameras = d.cameras;
        mics = d.mics;
        camera = cameras.find((c) => c.id === s.camera)?.id ?? cameras[0]?.id ?? '';
        mic = mics.find((m) => m.id === s.mic)?.id ?? mics[0]?.id ?? '';
      } catch (e) {
        error = errorText(e);
      }
    })();
  });

  $effect(() =>
    onEvent('editor-take', isObject, (v) => {
      const s = v.state;
      if (s === 'added') {
        phase = 'setup';
        onadded();
        onclose();
      } else if (s === 'failed') {
        phase = 'setup';
        error = typeof v.error === 'string' ? v.error : 'It could not be recorded.';
        if (v.kept) onkept();
      } else if (s === 'cancelled') {
        phase = 'setup';
      } else if (s === 'kept') {
        phase = 'setup';
        onkept();
      } else if (s === 'notice' && typeof v.text === 'string') {
        note = v.text;
      }
    }),
  );

  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

  async function start() {
    error = null;
    note = null;
    canceling = false;
    const mine = ++attempt;
    phase = 'starting';
    try {
      const r = voice ? await editor.voiceStart(mic || null) : await editor.takeStart(camera || null, mic);
      at = r.at_tl_ns;
    } catch (e) {
      if (!canceling) error = errorText(e);
      phase = 'setup';
      return;
    }
    if (canceling) return drop();
    phase = 'countdown';
    for (const n of [3, 2, 1]) {
      count = n;
      await wait(1000);
      if (phase !== 'countdown' || mine !== attempt) return;
    }
    try {
      await editor.takeRoll(sound);
      phase = 'recording';
    } catch (e) {
      error = errorText(e);
      await drop();
    }
  }

  async function stop() {
    phase = 'saving';
    try {
      await editor.takeStop();
    } catch (e) {
      error = errorText(e);
      phase = 'setup';
    }
  }

  /** While the camera opens there is nothing to stop yet: `start` drops it once it is open. */
  async function cancel() {
    if (phase === 'starting') canceling = true;
    else await drop();
  }

  async function drop() {
    try {
      await editor.takeCancel();
    } finally {
      phase = 'setup';
    }
  }

  function onkey(e: KeyboardEvent) {
    if (e.key === 'Escape' && (phase === 'countdown' || phase === 'starting')) void cancel();
    if (e.key === ' ' && phase === 'recording') {
      e.preventDefault();
      void stop();
    }
    return phase !== 'setup';
  }
</script>

<EditorPanel title={voice ? 'Record Voice-over' : 'Record Camera'} closable={phase === 'setup'} stage={phase} {onkey} {onclose}>
  {#if phase === 'setup'}
    {#if voice}
      <p class="caption muted">
        Records your voice from the playhead ({formatTime(playhead)}) while the video plays. It is added to the video's own sound, and
        cuts you make later leave it whole. Hold a frame (H) where you need more time to talk.
      </p>
    {:else}
    <p class="caption muted">
      Records you from the playhead ({formatTime(playhead)}) while the video plays. The take goes on the camera track there, over any
      camera already in that part.
    </p>
    <div class="row">
      <label for="take-camera">Camera</label>
      <select id="take-camera" bind:value={camera} disabled={!cameras.length}>
        {#each cameras as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
      </select>
    </div>
    {/if}
    <div class="row">
      <label for="take-mic">Microphone</label>
      <select id="take-mic" bind:value={mic}>
        {#each mics as m (m.id)}<option value={m.id}>{m.name}</option>{/each}
        {#if !voice}<option value="">None</option>{/if}
      </select>
    </div>
    <label class="check">
      <input type="checkbox" bind:checked={sound} />
      Play the video's sound (use headphones, or the microphone hears it)
    </label>
  {:else}
    <p class="caption summary tnum" role="status" aria-live="assertive">
      {#if phase === 'starting'}
        {canceling ? 'Canceling…' : voice ? 'Starting the microphone…' : 'Starting the camera…'}
      {:else if phase === 'countdown'}
        <span class="count">{count}</span> Recording starts…
      {:else if phase === 'recording'}
        <span class="dot" aria-hidden="true"></span> Recording {formatTime(Math.max(0, playhead - at))}
      {:else}
        Saving…
      {/if}
    </p>
  {/if}
  {#if error}<p class="caption err" role="alert">{error}</p>{/if}
  {#if note}<p class="caption err" role="status">{note}</p>{/if}
  <div class="actions">
    {#if phase === 'setup'}
      <button onclick={onclose}>Cancel</button>
      <button class="primary" disabled={voice ? !mics.length : !camera} onclick={() => void start()}>Record</button>
    {:else if phase === 'recording'}
      <button class="primary" onclick={() => void stop()}>Stop</button>
    {:else if phase !== 'saving'}
      <button disabled={canceling} onclick={() => void cancel()}>Cancel</button>
    {/if}
  </div>
</EditorPanel>

<style>
  .check {
    display: flex;
    align-items: flex-start;
    gap: 6px;
  }
  .summary {
    min-height: 1.6em;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .count {
    font-size: 20px;
    font-weight: 700;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--red);
  }
</style>
