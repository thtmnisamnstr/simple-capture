<script lang="ts">
  import { ZOOM_MAX, ZOOM_MIN, firstSpan, formatTime, zoomLabel, zoomRows, zoomView, type Clip, type Zoom } from '../../lib/editor.ts';
  import Icon from '../Icon.svelte';

  let {
    zooms,
    clips,
    selected,
    hasClicks,
    knowsClicks,
    aspect,
    thumb = null,
    onadd,
    onclicks,
    onselect,
    onchange,
    ondelete,
  }: {
    zooms: Zoom[];
    clips: Clip[];
    /** The selected zoom, or `null` for the list. */
    selected: Zoom | null;
    hasClicks: boolean;
    knowsClicks: boolean;
    /** The screen picture's width over its height. */
    aspect: number;
    /** A small picture of the screen at the playhead. */
    thumb?: string | null;
    onadd: () => void;
    onclicks: () => void;
    onselect: (id: string | null) => void;
    onchange: (zoom: Zoom, coalesce?: string) => void;
    ondelete: () => void;
  } = $props();

  const toWhat = $derived(knowsClicks ? 'Zoom to Clicks' : 'Zoom to Pointer');

  const rows = $derived(zoomRows(clips, zooms));
  const span = $derived(selected ? firstSpan(clips, selected) : null);
  const view = $derived(selected ? zoomView(selected) : null);
  const made = $derived(zooms.some((z) => z.auto));

  let map: HTMLDivElement | undefined = $state();
  let dragging = false;

  function place(x: number, y: number) {
    if (!selected) return;
    const c = (v: number) => Math.min(Math.max(v, 0), 1);
    onchange({ ...selected, focus_norm: { x: c(x), y: c(y) } }, 'zoom-focus');
  }

  function point(e: PointerEvent) {
    const r = map?.getBoundingClientRect();
    if (r && r.width > 0 && r.height > 0) place((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
  }

  function onkeydown(e: KeyboardEvent) {
    const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!step || !view) return;
    e.preventDefault();
    e.stopPropagation();
    const by = e.shiftKey ? 0.1 : 0.02;
    place(view.x + view.w / 2 + step[0] * by, view.y + view.h / 2 + step[1] * by);
  }
</script>

<div class="zoom">
  <div class="actions">
    <button class="primary" onclick={onadd} title="Zoom in on the screen from the playhead (Z)"><Icon name="zoom" size={14} /> Add Zoom</button>
    <button onclick={onclicks} disabled={!hasClicks} title={!hasClicks ? 'No clicks were kept with this recording' : knowsClicks ? 'Make zooms that follow the clicks in this recording' : 'Make zooms where the pointer stops in this recording'}>
      {made ? `Redo ${toWhat}` : toWhat}
    </button>
  </div>
  {#if selected && view}
    <button class="plain back" onclick={() => onselect(null)}>‹ All Zooms</button>
    <h2>{zoomLabel(selected)}</h2>
    <div class="group">
      <div class="grow">
        <span class="glabel">Size</span>
        <span class="gcontrol">
          <input
            type="range"
            min={ZOOM_MIN}
            max={ZOOM_MAX}
            step="0.1"
            aria-label="Zoom size"
            value={selected.scale}
            oninput={(e) => selected && onchange({ ...selected, scale: Number(e.currentTarget.value) }, 'zoom-scale')}
          />
          <span class="muted tnum">{selected.scale.toFixed(1)}×</span>
        </span>
      </div>
      <div class="grow stack">
        <span class="glabel">Shows</span>
        <div
          class="map"
          bind:this={map}
          style:aspect-ratio={aspect}
          style:max-width="{Math.round(150 * aspect)}px"
          style:background-image={thumb ? `url("${thumb}")` : undefined}
          role="slider"
          tabindex="0"
          aria-label="Place on the screen"
          aria-valuenow={Math.round(selected.focus_norm.x * 100)}
          aria-valuetext="{Math.round(selected.focus_norm.x * 100)}% across, {Math.round(selected.focus_norm.y * 100)}% down"
          {onkeydown}
          onpointerdown={(e) => {
            if (e.button !== 0) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            dragging = true;
            point(e);
          }}
          onpointermove={(e) => dragging && point(e)}
          onpointerup={() => (dragging = false)}
          onpointercancel={() => (dragging = false)}
        >
          <span class="view" style:left="{view.x * 100}%" style:top="{view.y * 100}%" style:width="{view.w * 100}%" style:height="{view.h * 100}%"></span>
        </div>
      </div>
      {#if span}
        <div class="grow">
          <span class="glabel">Time</span>
          <span class="gcontrol muted tnum">{formatTime(span[0])} – {formatTime(span[1])}</span>
        </div>
      {/if}
    </div>
    <p class="note caption">Drag the picture in the preview to choose what shows, and the zoom’s ends on the Zoom lane to change when. Zooms that touch move straight from one to the next.</p>
    <div class="actions">
      <button class="destructive" onclick={ondelete}><Icon name="trash" size={13} /> Delete Zoom</button>
    </div>
  {:else}
    <p class="empty">
      A zoom shows part of the screen larger for a while.
      {hasClicks ? `${toWhat} makes them from ${knowsClicks ? 'the clicks' : 'where the pointer stops'} in this recording; ones you add or change are kept.` : ''}
    </p>
    {#if rows.length}
      <h2>On the Timeline</h2>
      <div class="group" role="group" aria-label="Zooms">
        {#each rows as r (r.zoom.id)}
          <button
            class="grow listrow"
            aria-label="{r.label}, {r.at === null ? 'not on the timeline' : `at ${formatTime(r.at)}`}"
            title="Selects this zoom"
            onclick={() => onselect(r.zoom.id)}
          >
            <span class="glabel">{r.label}</span>
            <span class="gcontrol muted tnum">{r.at === null ? 'Not on the timeline' : formatTime(r.at)}</span>
          </button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .zoom {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  h2 {
    margin: 6px 0 -4px 10px;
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
    width: 120px;
  }
  .map {
    position: relative;
    width: 100%;
    align-self: center;
    border-radius: 4px;
    background: var(--fill-2) center / 100% 100% no-repeat;
    box-shadow: 0 0 0 1px var(--separator);
    overflow: hidden;
    cursor: crosshair;
    touch-action: none;
  }
  .view {
    position: absolute;
    border: 2px solid var(--accent);
    border-radius: 2px;
    box-shadow: 0 0 0 999px rgba(0, 0, 0, 0.35);
    pointer-events: none;
  }
  .listrow {
    width: 100%;
    border-radius: 0;
    box-shadow: none;
    background: transparent;
    justify-content: space-between;
  }
</style>
