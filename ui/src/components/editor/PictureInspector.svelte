<script lang="ts">
  import { SPEEDS, formatTime, sameSpeed } from '../../lib/editor.ts';
  import { cropChanges, cutoutName, lookName } from '../../lib/effects.ts';
  import { basename, scUrl } from '../../lib/format.ts';
  import type { Spot } from '../../lib/motion.ts';
  import { PICTURE_FADE_NS, PLACES, pictureAt, pictureLabel, pictureSpot, placed, respeedFilm, type Picture } from '../../lib/pictures.ts';
  import type { Size } from '../../lib/geometry.ts';
  import Icon from '../Icon.svelte';
  import CropRows from './CropRows.svelte';
  import CutoutRows from './CutoutRows.svelte';
  import ItemList from './ItemList.svelte';
  import LookRows from './LookRows.svelte';
  import MotionRows from './MotionRows.svelte';
  import Section from './Section.svelte';

  let {
    items,
    selected,
    canvas,
    playhead,
    people,
    onadd,
    onaddvideo,
    onaddsticker,
    onseek,
    onasset,
    onseal,
    onselect,
    onchange,
    onorder,
    onduplicate,
    onwhole,
    ondelete,
  }: {
    items: Picture[];
    /** The selected picture, or `null` for the list. */
    selected: Picture | null;
    canvas: Size;
    playhead: number;
    /** Whether people can be found in a video here. */
    people: boolean;
    onadd: () => void;
    onaddvideo: () => void;
    onaddsticker: () => void;
    onseek: (tl: number) => void;
    /** Asks for a picture and copies it into the project. */
    onasset: () => Promise<string | null>;
    onseal: () => void;
    onselect: (id: string | null) => void;
    onchange: (item: Picture, coalesce?: string) => void;
    onorder: (dir: 1 | -1) => void;
    onduplicate: () => void;
    /** Shows it from the start of the video to its end. */
    onwhole: () => void;
    ondelete: () => void;
  } = $props();

  const rows = $derived([...items].sort((a, b) => a.start_tl_ns - b.start_tl_ns).map((p) => ({ id: p.id, label: pictureLabel(p), at: p.start_tl_ns })));
  const spot = $derived(selected ? pictureSpot(selected, playhead) : null);

  function setSpot(patch: Partial<Spot>, coalesce?: string) {
    if (selected) onchange(pictureAt(selected, playhead, patch), coalesce);
  }
</script>

{#snippet slider(label: string, value: number, min: number, max: number, step: number, set: (v: number, coalesce: string) => void, shown: string)}
  <div class="grow">
    <span class="glabel">{label}</span>
    <span class="gcontrol">
      <input
        type="range"
        {min}
        {max}
        {step}
        {value}
        aria-label={label}
        oninput={(e) => set(Number(e.currentTarget.value), `picture-${label}`)}
      />
      <span class="num tnum">{shown}</span>
    </span>
  </div>
{/snippet}

<div class="pictures">
  <div class="actions">
    <button class={{ primary: !selected }} onclick={onadd}><Icon name="picture" size={14} /> Picture…</button>
    <button onclick={onaddvideo}><Icon name="film" size={14} /> Video…</button>
    <button onclick={onaddsticker}><Icon name="smile" size={14} /> Sticker…</button>
  </div>
  {#if selected && spot}
    {const p = $derived(selected)}
    {const file = $derived(`${scUrl('asset')}/${encodeURIComponent(basename(p.file))}`)}
    <button class="plain back" onclick={() => onselect(null)}>‹ All Pictures</button>
    <div class="group">
      {@render slider('Size', Math.min(spot.size, 2), 0.05, 2, 0.01, (size, c) => setSpot({ size }, c), `${Math.round(spot.size * 100)}%`)}
      <div class="grow">
        <span class="glabel">Position</span>
        <span class="gcontrol places">
          {#each PLACES as at (at.label)}
            <button class="icon" aria-label={at.label} title={at.label} onclick={() => setSpot({ center_norm: placed({ ...p, size_norm: spot.size }, canvas, at) })}>{at.sign}</button>
          {/each}
        </span>
      </div>
      {@render slider('Turn', spot.rotation_deg, -180, 180, 1, (rotation_deg, c) => setSpot({ rotation_deg }, c), `${Math.round(spot.rotation_deg)}°`)}
      {@render slider('Opacity', spot.opacity, p.motion?.length ? 0 : 0.05, 1, 0.01, (opacity, c) => setSpot({ opacity }, c), `${Math.round(spot.opacity * 100)}%`)}
      {@render slider('Corners', p.corner_radius, 0, 1, 0.01, (corner_radius, c) => onchange({ ...p, corner_radius }, c), `${Math.round(p.corner_radius * 100)}%`)}
      <div class="grow">
        <span class="glabel">Fade in and out</span>
        <span class="gcontrol">
          <input
            type="checkbox"
            class="switch"
            aria-label="Fade in and out"
            checked={p.fade_ns > 0}
            onchange={(e) => onchange({ ...p, fade_ns: e.currentTarget.checked ? PICTURE_FADE_NS : 0 })}
          />
        </span>
      </div>
      <div class="grow">
        <span class="glabel">Time</span>
        <span class="gcontrol">
          <span class="muted tnum time">{formatTime(p.start_tl_ns)} – {formatTime(p.end_tl_ns)}</span>
          {#if !p.film}<button class="plain" onclick={onwhole}>Whole Video</button>{/if}
        </span>
      </div>
      {#if p.film}
        {const film = $derived(p.film)}
        <div class="grow stack">
          <span class="glabel">Speed</span>
          <div class="segmented" role="radiogroup" aria-label="Speed">
            {#each SPEEDS as s (s.label)}
              <button role="radio" aria-checked={sameSpeed(film.speed, s.speed)} onclick={() => onchange(respeedFilm(p, s.speed))}>{s.label}</button>
            {/each}
          </div>
          {#if film.sound_id}<span class="caption">How loud it plays is under Audio.</span>{/if}
        </div>
      {/if}
    </div>
    <Section id="picture-motion" title="Movement" summary={p.motion?.length ? `${p.motion.length} keyframes` : 'Stays still'}>
      <MotionRows
        keys={p.motion ?? []}
        home={p.center_norm}
        len={p.end_tl_ns - p.start_tl_ns}
        at={playhead - p.start_tl_ns}
        onchange={(motion) => onchange({ ...p, motion })}
        onseek={(at) => onseek(p.start_tl_ns + at)}
      />
    </Section>
    <Section id="picture-crop" title="Crop and Turn" summary={cropChanges(p.crop) ? 'Changed' : ''}>
      <CropRows crop={p.crop ?? null} picture={file} px={p.px} straighten={false} onchange={(crop, c) => onchange({ ...p, crop }, c)} {onseal} />
    </Section>
    {#if p.film}
      <Section id="picture-look" title="Filters and Colour" summary={lookName(p.look)}>
        <LookRows look={p.look ?? null} strip="{scUrl('looks')}/asset/{encodeURIComponent(basename(p.file))}" onchange={(look, c) => onchange({ ...p, look }, c)} />
      </Section>
      <Section id="picture-cutout" title="Green Screen" summary={cutoutName(p.cutout)}>
        <CutoutRows cutout={p.cutout ?? null} {people} picture={file} under="What it lies on" onchange={(cutout, c) => onchange({ ...p, cutout }, c)} onfile={onasset} />
      </Section>
    {/if}
    <p class="note caption">Drag it on the preview to move it, or its corners to resize it. Drag its ends on the Picture lane to change when it shows.</p>
    <div class="actions">
      <button onclick={onduplicate} title="Duplicate (⌘D)">Duplicate</button>
      {#if items.length > 1}
        <button onclick={() => onorder(1)}>Bring to Front</button>
        <button onclick={() => onorder(-1)}>Send to Back</button>
      {/if}
      <button class="destructive" onclick={ondelete}><Icon name="trash" size={13} /> Delete</button>
    </div>
  {:else}
    <p class="empty">Put a logo, a photo, another video, a sticker or an emoji over the video. You can also drop a PNG or JPEG on this window.</p>
    <ItemList {rows} name="Pictures, videos and stickers" one="item" {onselect} />
  {/if}
</div>

<style>
  .pictures {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .places {
    gap: 4px;
  }
  .empty {
    color: var(--label-2);
    padding: 6px 4px;
  }
  .note {
    color: var(--label-2);
    padding: 0 4px;
  }
  .back {
    align-self: flex-start;
  }
  .gcontrol input[type='range'] {
    width: 130px;
  }
  .time {
    white-space: nowrap;
  }
  .num {
    min-width: 38px;
    text-align: right;
    color: var(--label-2);
    font-size: 11px;
  }
</style>
