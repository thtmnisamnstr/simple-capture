<script lang="ts">
  import { SPEEDS, formatTime, sameSpeed, soundKind, soundLen, soundName, speedLabel, type DocUpdate, type EditOp, type EditorTrack, type Sound } from '../../lib/editor.ts';
  import { speechOf } from '../../lib/speech.ts';
  import SpeechRows from './SpeechRows.svelte';

  const FADE_MAX_NS = 10_000_000_000;
  const DUCK_DB = 12;

  let {
    sound,
    tracks,
    total,
    playhead,
    revision,
    onedit,
    onseek,
    onspeech,
    onupdate,
    onchange,
    onsplit,
    onrepeat,
    ondelete,
  }: {
    sound: Sound;
    tracks: EditorTrack[];
    /** How long the video is. */
    total: number;
    playhead: number;
    revision: number;
    onedit: (op: EditOp) => void;
    onseek: (tl: number) => void;
    onspeech: (track: string) => void;
    onupdate: (u: DocUpdate) => void;
    onchange: (item: Sound, coalesce?: string) => void;
    onsplit: () => void;
    onrepeat: () => void;
    ondelete: () => void;
  } = $props();

  const music = $derived(soundKind(tracks, sound) === 'music');
  const speech = $derived(speechOf(tracks, sound));
  const speed = $derived(sound.speed ?? SPEEDS[1].speed);
  const end = $derived(sound.start_tl_ns + soundLen(sound));
</script>

<h2>{soundName(tracks, sound.track_id)}</h2>
{#if speech}
  <SpeechRows {sound} {speech} {playhead} {total} {revision} {onedit} {onseek} onchangetext={() => onspeech(sound.track_id)} {onupdate} />
{/if}
<div class="group">
  <div class="grow">
    <span class="glabel">Length</span>
    <span class="gcontrol muted tnum">{formatTime(soundLen(sound))}</span>
  </div>
  <div class="grow stack">
    <span class="glabel">Speed{SPEEDS.some((s) => sameSpeed(speed, s.speed)) ? '' : ` (${speedLabel(speed)})`}</span>
    <div class="segmented" role="radiogroup" aria-label="Speed">
      {#each SPEEDS as s (s.label)}
        <button role="radio" aria-checked={sameSpeed(speed, s.speed)} onclick={() => onchange({ ...sound, speed: s.speed })}>{s.label}</button>
      {/each}
    </div>
  </div>
  {#each [['fade_in_ns', 'Fade in'], ['fade_out_ns', 'Fade out']] as const as [k, label] (k)}
    {const v = $derived(sound[k] ?? 0)}
    <div class="grow">
      <span class="glabel">{label}</span>
      <span class="gcontrol">
        <input type="range" min="0" max={FADE_MAX_NS} step={100_000_000} value={v} aria-label={label} oninput={(e) => onchange({ ...sound, [k]: Number(e.currentTarget.value) }, `sound-${k}`)} />
        <span class="num tnum">{v ? `${(v / 1e9).toFixed(1)} s` : 'Off'}</span>
      </span>
    </div>
  {/each}
  {#if music}
    <div class="grow">
      <span class="glabel">Quieter while someone speaks</span>
      <span class="gcontrol">
        <input
          type="checkbox"
          class="switch"
          aria-label="Quieter while someone speaks"
          checked={(sound.duck_db ?? 0) > 0}
          onchange={(e) => onchange({ ...sound, duck_db: e.currentTarget.checked ? DUCK_DB : 0 })}
        />
      </span>
    </div>
  {/if}
</div>
<div class="actions">
  <button onclick={onsplit}>Split at Playhead</button>
  {#if music}<button onclick={onrepeat} disabled={total - end < 100_000_000} title="Plays it again and again until the video ends">Repeat to the End</button>{/if}
  <button class="destructive" onclick={ondelete}>Delete</button>
</div>

<style>
  h2 {
    margin: 6px 0 -4px 10px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .gcontrol input[type='range'] {
    width: 120px;
  }
  .num {
    min-width: 38px;
    text-align: right;
    color: var(--label-2);
    font-size: 11px;
  }
</style>
