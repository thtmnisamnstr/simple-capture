<script lang="ts">
  import { CROP, WHOLE, cropChanges, cropOf, dragCrop, fitted, flipped, shapedRect, turnedOnce, turnedSize, type Crop, type Rect } from '../../lib/effects.ts';
  import { perFrame } from '../../lib/editor.ts';
  import type { Size } from '../../lib/geometry.ts';
  import SliderRow from './SliderRow.svelte';

  let {
    crop,
    picture,
    px = null,
    straighten = true,
    onchange,
    onseal,
    onall,
  }: {
    crop: Crop | null;
    /** The whole picture, as it was before any crop. */
    picture: string | null;
    /** Its size, when that is known without the picture. */
    px?: Size | null;
    /** Whether it can be turned by some degrees here. */
    straighten?: boolean;
    onchange: (crop: Crop | null, coalesce?: string) => void;
    onseal: () => void;
    /** Gives every clip this crop. */
    onall?: () => void;
  } = $props();

  const MOST = { w: 308, h: 210 };
  let loaded = $state<Size | null>(null);
  const size = $derived(px ?? loaded ?? { w: 1920, h: 1080 });
  const c = $derived(cropOf(crop));
  const turned = $derived(turnedSize(c, size));
  const k = $derived(Math.min(MOST.w / turned.w, MOST.h / turned.h));
  const box = $derived({ w: turned.w * k, h: turned.h * k });
  const shown = $derived(fitted(c, size));

  const SHAPES: [string, number | null][] = [
    ['Free', null],
    ['16:9', 16 / 9],
    ['4:3', 4 / 3],
    ['1:1', 1],
    ['4:5', 4 / 5],
    ['9:16', 9 / 16],
  ];
  let shape = $state('Free');
  const ratio = $derived(SHAPES.find(([s]) => s === shape)?.[1] ?? null);

  const set = (next: Crop, coalesce?: string) => onchange(cropChanges(next) ? next : null, coalesce);

  function setShape(s: string) {
    shape = s;
    const r = SHAPES.find(([x]) => x === s)?.[1];
    if (r) set({ ...c, rect_norm: shapedRect(c.rect_norm, r, turned) });
  }

  let drag: { x: number; y: number; part: [number, number] | null; from: Rect } | null = null;
  const frames = perFrame<Rect>((rect_norm) => set({ ...c, rect_norm }, 'crop-drag'));

  function down(e: PointerEvent, part: [number, number] | null) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    drag = { x: e.clientX, y: e.clientY, part, from: { ...shown } };
  }
  function move(e: PointerEvent) {
    if (drag) frames.push(dragCrop(drag.from, (e.clientX - drag.x) / box.w, (e.clientY - drag.y) / box.h, drag.part, ratio, turned));
  }
  function up() {
    if (!drag) return;
    drag = null;
    frames.flush();
    onseal();
  }

  const PARTS: [number, number][] = [[-1, -1], [0, -1], [1, -1], [-1, 0], [1, 0], [-1, 1], [0, 1], [1, 1]];
  const cursor = ([x, y]: [number, number]) => (x === 0 ? 'ns-resize' : y === 0 ? 'ew-resize' : x === y ? 'nwse-resize' : 'nesw-resize');

  function nudge(e: KeyboardEvent) {
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!by) return;
    e.preventDefault();
    e.stopPropagation();
    const step = e.shiftKey ? 0.05 : 0.01;
    set({ ...c, rect_norm: dragCrop(shown, by[0] * step, by[1] * step, e.altKey ? [1, 1] : null, e.altKey ? ratio : null, turned) }, 'crop-nudge');
  }
</script>

<svelte:window onpointermove={move} onpointerup={up} onpointercancel={up} />

<div class="stage" style:width="{box.w}px" style:height="{box.h}px">
  {#if picture}
    <img
      src={picture}
      alt="Everything before the crop"
      draggable="false"
      style:width="{size.w * k}px"
      style:height="{size.h * k}px"
      style:transform="translate(-50%, -50%) rotate({c.angle_deg}deg) scaleX({c.flip ? -1 : 1}) rotate({c.quarter_turns * 90}deg)"
      onload={(e) => {
        const img = e.currentTarget as HTMLImageElement;
        loaded = { w: img.naturalWidth, h: img.naturalHeight };
      }}
    />
  {/if}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="shown"
    role="application"
    aria-label="What shows: {Math.round(shown.w * 100)}% wide and {Math.round(shown.h * 100)}% high. The arrow keys move it, with Option they change its size."
    tabindex="0"
    style:left="{shown.x * box.w}px"
    style:top="{shown.y * box.h}px"
    style:width="{shown.w * box.w}px"
    style:height="{shown.h * box.h}px"
    onpointerdown={(e) => down(e, null)}
    onkeydown={nudge}
  >
    {#each PARTS as p (`${p}`)}
      <span
        class={['grip', { side: p[0] === 0 || p[1] === 0 }]}
        style:left="{(p[0] + 1) * 50}%"
        style:top="{(p[1] + 1) * 50}%"
        style:cursor={cursor(p)}
        role="presentation"
        onpointerdown={(e) => down(e, p)}
      ></span>
    {/each}
  </div>
</div>

<div class="group">
  <div class="grow stack">
    <span class="segmented" role="radiogroup" aria-label="Shape of the crop">
      {#each SHAPES as [s] (s)}
        <button role="radio" aria-checked={shape === s} onclick={() => setShape(s)}>{s}</button>
      {/each}
    </span>
  </div>
  {#if straighten}
    <SliderRow label="Straighten" min={-CROP.angle} max={CROP.angle} step={0.5} value={c.angle_deg} reset={0} shown="{c.angle_deg.toFixed(1)}°" oninput={(angle_deg) => set({ ...c, angle_deg }, 'crop-angle')} />
  {/if}
</div>
<div class="actions">
  <button title="Turns the picture a quarter to the right" onclick={() => ((shape = 'Free'), set(turnedOnce(c)))}>Turn</button>
  <button aria-pressed={c.flip} title="Mirrors the picture" onclick={() => set(flipped(c))}>Mirror</button>
  <button disabled={!cropChanges(crop)} onclick={() => ((shape = 'Free'), onchange(null))}>Reset</button>
  {#if onall}<button onclick={onall}>Use on All Clips</button>{/if}
</div>

<style>
  .stage {
    position: relative;
    align-self: center;
    overflow: hidden;
    border-radius: 4px;
    background: #000;
    touch-action: none;
  }
  img {
    position: absolute;
    left: 50%;
    top: 50%;
    max-width: none;
    pointer-events: none;
  }
  .shown {
    position: absolute;
    box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.55);
    outline: 1.5px solid #fff;
    outline-offset: -1.5px;
    cursor: move;
    background:
      linear-gradient(to right, transparent calc(33.33% - 0.5px), rgba(255, 255, 255, 0.4) 33.33%, transparent calc(33.33% + 0.5px), transparent calc(66.66% - 0.5px), rgba(255, 255, 255, 0.4) 66.66%, transparent calc(66.66% + 0.5px)),
      linear-gradient(to bottom, transparent calc(33.33% - 0.5px), rgba(255, 255, 255, 0.4) 33.33%, transparent calc(33.33% + 0.5px), transparent calc(66.66% - 0.5px), rgba(255, 255, 255, 0.4) 66.66%, transparent calc(66.66% + 0.5px));
  }
  .shown:focus-visible {
    outline-color: var(--accent);
    box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.55);
  }
  .grip {
    position: absolute;
    width: 14px;
    height: 14px;
    margin: -7px 0 0 -7px;
  }
  .grip::after {
    content: '';
    position: absolute;
    inset: 3px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 0 0 0.5px rgba(0, 0, 0, 0.5);
  }
  .grip.side::after {
    inset: 4.5px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
