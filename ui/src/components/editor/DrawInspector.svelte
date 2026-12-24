<script lang="ts">
  import { DRAW_COLORS, DRAW_KINDS, drawLabel, drawRows, firstSpan, formatTime, type Annotation, type Clip, type DrawKind } from '../../lib/editor.ts';
  import { hexToRgba, rgbaToHex } from '../../lib/backgrounds.ts';
  import Icon from '../Icon.svelte';

  let {
    items,
    clips,
    selected,
    drawing,
    canDraw,
    ondraw,
    onselect,
    onchange,
    ondelete,
  }: {
    items: Annotation[];
    clips: Clip[];
    /** The selected drawing, or `null` for the list. */
    selected: Annotation | null;
    drawing: DrawKind | null;
    /** The preview shows the screen picture, so it can be drawn on. */
    canDraw: boolean;
    ondraw: (kind: DrawKind | null) => void;
    onselect: (id: string | null) => void;
    onchange: (item: Annotation, coalesce?: string) => void;
    ondelete: () => void;
  } = $props();

  const rows = $derived(drawRows(clips, items));
  const span = $derived(selected ? firstSpan(clips, selected) : null);
  const hex = $derived(selected ? rgbaToHex(selected.color) : '');
</script>

<div class="draw">
  <div class="actions" role="group" aria-label="Draw">
    {#each DRAW_KINDS as k (k.kind)}
      <button aria-pressed={drawing === k.kind} disabled={!canDraw && drawing !== k.kind} onclick={() => ondraw(drawing === k.kind ? null : k.kind)} title={k.title}>
        <Icon name={k.icon} size={14} /> {k.label}
      </button>
    {/each}
  </div>
  {#if drawing}
    <p class="drawing" role="status">{drawing === 'arrow' ? 'Drag on the preview from the arrow’s tail to what it points at.' : 'Drag across the preview over what to mark.'}</p>
  {/if}
  {#if selected}
    <button class="plain back" onclick={() => onselect(null)}>‹ All Drawings</button>
    <h2>{drawLabel(selected.kind)}</h2>
    <div class="group">
      <div class="grow stack">
        <span class="glabel">Color</span>
        <div class="swatches" role="radiogroup" aria-label="Color">
          {#each DRAW_COLORS as c (c.hex)}
            <button class="swatch" role="radio" aria-checked={hex === c.hex} aria-label={c.name} title={c.name} style:background={c.hex} onclick={() => selected && onchange({ ...selected, color: hexToRgba(c.hex) })}></button>
          {/each}
          <input type="color" aria-label="Other color" value={hex} oninput={(e) => selected && onchange({ ...selected, color: hexToRgba(e.currentTarget.value) }, 'draw-color')} />
        </div>
      </div>
      {#if selected.kind !== 'highlight'}
        <div class="grow">
          <span class="glabel">Thickness</span>
          <span class="gcontrol">
            <input
              type="range"
              min="3"
              max="30"
              step="1"
              aria-label="Thickness"
              value={selected.width_1080}
              oninput={(e) => selected && onchange({ ...selected, width_1080: Number(e.currentTarget.value) }, 'draw-width')}
            />
          </span>
        </div>
      {/if}
      {#if span}
        <div class="grow">
          <span class="glabel">Time</span>
          <span class="gcontrol muted tnum">{formatTime(span[0])} – {formatTime(span[1])}</span>
        </div>
      {/if}
    </div>
    <p class="note caption">Drag it on the preview to move it, or its handles to reshape it. Drag its ends on the Draw lane to change when it shows.</p>
    <div class="actions">
      <button class="destructive" onclick={ondelete}><Icon name="trash" size={13} /> Delete</button>
    </div>
  {:else}
    <p class="empty">Point at something, box it or highlight it. Drawings stay on what they mark through cuts and zooms.</p>
    {#if rows.length}
      <h2>On the Timeline</h2>
      <div class="group" role="group" aria-label="Drawings">
        {#each rows as r (r.item.id)}
          <button
            class="grow listrow"
            aria-label="{r.label}, {r.at === null ? 'not on the timeline' : `at ${formatTime(r.at)}`}"
            title="Selects this drawing"
            onclick={() => onselect(r.item.id)}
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
  .draw {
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
  .drawing {
    color: var(--accent-ink);
    padding: 0 4px;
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
  .swatches {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 7px;
  }
  .swatch {
    width: 22px;
    height: 22px;
    min-height: 22px;
    padding: 0;
    border-radius: 6px;
    box-shadow: inset 0 0 0 0.5px rgba(0, 0, 0, 0.25);
  }
  .swatch[aria-checked='true'] {
    box-shadow: 0 0 0 2px var(--window), 0 0 0 4px var(--accent);
  }
  input[type='color'] {
    width: 30px;
    height: 22px;
    padding: 2px;
    border: none;
    border-radius: 6px;
    background: var(--control);
    box-shadow: var(--control-edge);
  }
  .listrow {
    width: 100%;
    border-radius: 0;
    box-shadow: none;
    background: transparent;
    justify-content: space-between;
  }
</style>
