<script lang="ts">
  import { formatTime } from '../../lib/editor.ts';
  import { PICTURE_FADE_NS, PLACES, placed, type Picture } from '../../lib/pictures.ts';
  import type { Size } from '../../lib/geometry.ts';
  import Icon from '../Icon.svelte';
  import ItemList from './ItemList.svelte';

  let {
    items,
    selected,
    canvas,
    onadd,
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
    onadd: () => void;
    onselect: (id: string | null) => void;
    onchange: (item: Picture, coalesce?: string) => void;
    onorder: (dir: 1 | -1) => void;
    onduplicate: () => void;
    /** Shows it from the start of the video to its end. */
    onwhole: () => void;
    ondelete: () => void;
  } = $props();

  const rows = $derived([...items].sort((a, b) => a.start_tl_ns - b.start_tl_ns).map((p) => ({ id: p.id, label: 'Picture', at: p.start_tl_ns })));
</script>

{#snippet slider(label: string, value: number, min: number, max: number, step: number, set: (v: number) => Partial<Picture>, shown: string)}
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
        oninput={(e) => selected && onchange({ ...selected, ...set(Number(e.currentTarget.value)) }, `picture-${label}`)}
      />
      <span class="num tnum">{shown}</span>
    </span>
  </div>
{/snippet}

<div class="pictures">
  <div class="actions">
    <button class={{ primary: !selected }} onclick={onadd}><Icon name="picture" size={14} /> Add Picture…</button>
  </div>
  {#if selected}
    {const p = $derived(selected)}
    <button class="plain back" onclick={() => onselect(null)}>‹ All Pictures</button>
    <div class="group">
      {@render slider('Size', Math.min(p.size_norm, 2), 0.05, 2, 0.01, (v) => ({ size_norm: v }), `${Math.round(p.size_norm * 100)}%`)}
      <div class="grow">
        <span class="glabel">Position</span>
        <span class="gcontrol places">
          {#each PLACES as at (at.label)}
            <button class="icon" aria-label={at.label} title={at.label} onclick={() => onchange({ ...p, center_norm: placed(p, canvas, at) })}>{at.sign}</button>
          {/each}
        </span>
      </div>
      {@render slider('Turn', p.rotation_deg, -180, 180, 1, (v) => ({ rotation_deg: v }), `${Math.round(p.rotation_deg)}°`)}
      {@render slider('Opacity', p.opacity, 0.05, 1, 0.01, (v) => ({ opacity: v }), `${Math.round(p.opacity * 100)}%`)}
      {@render slider('Corners', p.corner_radius, 0, 1, 0.01, (v) => ({ corner_radius: v }), `${Math.round(p.corner_radius * 100)}%`)}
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
          <button class="plain" onclick={onwhole}>Whole Video</button>
        </span>
      </div>
    </div>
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
    <p class="empty">Put a logo, a photo or a screenshot over the video. You can also drop a PNG or JPEG on this window.</p>
    <ItemList {rows} name="Pictures" one="picture" {onselect} />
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
