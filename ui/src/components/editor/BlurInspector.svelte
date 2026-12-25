<script lang="ts">
  import { blurLabel, blurRows, firstSpan, formatTime, type Clip, type RedactStyle, type Redaction } from '../../lib/editor.ts';
  import Icon from '../Icon.svelte';

  let {
    boxes,
    clips,
    selected,
    drawing,
    canDraw,
    onadd,
    ondraw,
    onselect,
    onstyle,
    ondelete,
    onfind,
  }: {
    boxes: Redaction[];
    clips: Clip[];
    /** The selected box, or `null` for the list. */
    selected: Redaction | null;
    drawing: boolean;
    /** The preview shows the screen picture, so a box can be drawn on it. */
    canDraw: boolean;
    onadd: () => void;
    ondraw: (on: boolean) => void;
    onselect: (id: string | null) => void;
    onstyle: (box: Redaction, style: RedactStyle) => void;
    ondelete: () => void;
    /** Opens the search for text to hide, where this computer can do it. */
    onfind?: () => void;
  } = $props();

  const rows = $derived(blurRows(clips, boxes));
  const span = $derived(selected ? firstSpan(clips, selected) : null);
  const LOOKS: [RedactStyle, string][] = [
    ['pixelate', 'Blur'],
    ['black', 'Black'],
  ];
</script>

<div class="blur">
  <div class="actions">
    <button class="primary" onclick={onadd} title="Add a blur box in the middle of the screen from the playhead (B)"><Icon name="blur" size={14} /> Add Box</button>
    <button aria-pressed={drawing} disabled={!canDraw && !drawing} onclick={() => ondraw(!drawing)} title="Drag a box out on the preview">
      {drawing ? 'Cancel Drawing' : 'Draw Box'}
    </button>
  </div>
  {#if drawing}
    <p class="drawing" role="status">Drag across the preview over what to hide.</p>
  {/if}
  {#if selected}
    <button class="plain back" onclick={() => onselect(null)}>‹ All Boxes</button>
    <h2>{blurLabel(selected.style)}</h2>
    <div class="group">
      <div class="grow">
        <span class="glabel">Look</span>
        <span class="gcontrol">
          <span class="segmented" role="radiogroup" aria-label="Look">
            {#each LOOKS as [style, label] (style)}
              <button role="radio" aria-checked={selected.style === style} onclick={() => selected && selected.style !== style && onstyle(selected, style)}>{label}</button>
            {/each}
          </span>
        </span>
      </div>
      {#if span}
        <div class="grow">
          <span class="glabel">Shows</span>
          <span class="gcontrol muted tnum">{formatTime(span[0])} – {formatTime(span[1])}</span>
        </div>
      {/if}
    </div>
    <p class="note caption">Drag the box’s ends on the Blur lane to change when it shows.</p>
    <div class="actions">
      <button class="destructive" onclick={ondelete}><Icon name="trash" size={13} /> Delete Box</button>
    </div>
  {:else}
    <p class="empty">A box hides part of the screen with a mosaic or black. Drag it on the preview to move it, and its corners to resize it.</p>
    {#if onfind}
      <div class="actions"><button onclick={onfind} title="Look for email addresses, card numbers, access keys and passwords">Find Text to Hide…</button></div>
    {/if}
    {#if rows.length}
      <h2>On the Timeline</h2>
      <div class="group" role="group" aria-label="Blur boxes">
        {#each rows as r (r.box.id)}
          <button
            class="grow listrow"
            aria-label="{r.label}, {r.at === null ? 'not on the timeline' : `at ${formatTime(r.at)}`}"
            title="Selects this box"
            onclick={() => onselect(r.box.id)}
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
  .blur {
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
  .listrow {
    width: 100%;
    border-radius: 0;
    box-shadow: none;
    background: transparent;
    justify-content: space-between;
  }
</style>
