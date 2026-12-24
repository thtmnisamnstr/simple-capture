<script lang="ts">
  import { drawnShape, reshape, type Annotation, type DrawKind, type DrawPart } from '../../lib/editor.ts';
  import type { PointF } from '../../lib/types.ts';

  let {
    items,
    selected,
    drawing,
    w,
    h,
    onselect,
    onchange,
    onseal,
    ondrawn,
  }: {
    items: Annotation[];
    selected: string | null;
    drawing: DrawKind | null;
    /** The whole screen picture's size here; fractions of it place the shapes. */
    w: number;
    h: number;
    onselect: (id: string) => void;
    onchange: (item: Annotation, coalesce: string) => void;
    onseal: () => void;
    ondrawn: (kind: DrawKind, from: PointF, to: PointF) => void;
  } = $props();

  let svg: SVGSVGElement | undefined = $state();
  let drag: { x: number; y: number; part: DrawPart; start: Annotation } | null = null;
  let queued: Annotation | null = null;
  let stroke = $state<{ from: PointF; to: PointF } | null>(null);

  const at = (e: PointerEvent): PointF => {
    const r = svg!.getBoundingClientRect();
    return { x: (e.clientX - r.left) / w, y: (e.clientY - r.top) / h };
  };

  function grab(e: PointerEvent, item: Annotation, part: DrawPart) {
    if (e.button !== 0 || drawing) return;
    e.preventDefault();
    e.stopPropagation();
    if (selected !== item.id) onselect(item.id);
    drag = { x: e.clientX, y: e.clientY, part, start: $state.snapshot(item) as Annotation };
  }

  function onmove(e: PointerEvent) {
    if (stroke) {
      stroke = { ...stroke, to: at(e) };
      return;
    }
    if (!drag || w <= 0 || h <= 0) return;
    const first = queued === null;
    queued = reshape(drag.start, (e.clientX - drag.x) / w, (e.clientY - drag.y) / h, drag.part);
    if (first)
      requestAnimationFrame(() => {
        const next = queued;
        queued = null;
        if (next) onchange(next, 'draw-drag');
      });
  }

  function onup(e: PointerEvent) {
    if (stroke) {
      const s = { ...stroke, to: at(e) };
      stroke = null;
      if (drawing && drawnShape(drawing, s.from, s.to)) ondrawn(drawing, s.from, s.to);
      return;
    }
    if (!drag) return;
    drag = null;
    if (queued) {
      onchange(queued, 'draw-drag');
      queued = null;
    }
    onseal();
  }

  const box = (a: PointF, b: PointF) => ({ x: Math.min(a.x, b.x) * w, y: Math.min(a.y, b.y) * h, width: Math.abs(a.x - b.x) * w, height: Math.abs(a.y - b.y) * h });
  const handles = (a: Annotation): { part: DrawPart; x: number; y: number }[] => {
    const [f, t] = [a.from_norm, a.to_norm];
    const ends = [
      { part: 'from' as const, x: f.x, y: f.y },
      { part: 'to' as const, x: t.x, y: t.y },
    ];
    return a.kind === 'arrow' ? ends : [...ends, { part: 'from_to' as const, x: f.x, y: t.y }, { part: 'to_from' as const, x: t.x, y: f.y }];
  };
</script>

<svelte:window onpointermove={onmove} onpointerup={onup} onpointercancel={() => ((drag = null), (stroke = null))} />

<svg
  bind:this={svg}
  width={w}
  height={h}
  role="presentation"
  class={{ armed: drawing !== null }}
  onpointerdown={(e) => {
    if (!drawing || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    stroke = { from: at(e), to: at(e) };
  }}
>
  {#if drawing}<rect class="area" width={w} height={h} />{/if}
  {#each items as a (a.id)}
    {#if a.kind === 'arrow'}
      <line class="hit" x1={a.from_norm.x * w} y1={a.from_norm.y * h} x2={a.to_norm.x * w} y2={a.to_norm.y * h} role="presentation" onpointerdown={(e) => grab(e, a, 'all')} />
    {:else}
      <rect class="hit" {...box(a.from_norm, a.to_norm)} role="presentation" onpointerdown={(e) => grab(e, a, 'all')} />
    {/if}
    {#if a.id === selected && !drawing}
      {#if a.kind !== 'arrow'}<rect class="edge" {...box(a.from_norm, a.to_norm)} />{/if}
      {#each handles(a) as p (p.part)}
        <circle class="knob" cx={p.x * w} cy={p.y * h} r="6" role="presentation" onpointerdown={(e) => grab(e, a, p.part)} />
      {/each}
    {/if}
  {/each}
  {#if stroke}
    {#if drawing === 'arrow'}
      <line class="drawn" x1={stroke.from.x * w} y1={stroke.from.y * h} x2={stroke.to.x * w} y2={stroke.to.y * h} />
    {:else}
      <rect class="drawn" {...box(stroke.from, stroke.to)} />
    {/if}
  {/if}
</svg>

<style>
  svg {
    position: absolute;
    overflow: visible;
    pointer-events: none;
    touch-action: none;
  }
  .armed .area {
    pointer-events: all;
    cursor: crosshair;
    fill: rgba(0, 0, 0, 0.15);
  }
  .hit {
    pointer-events: all;
    fill: transparent;
    stroke: transparent;
    stroke-width: 16px;
    cursor: grab;
  }
  .armed .hit {
    pointer-events: none;
  }
  .edge {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1px;
  }
  .knob {
    pointer-events: all;
    fill: #fff;
    stroke: var(--accent);
    stroke-width: 2px;
    cursor: move;
  }
  .drawn {
    fill: color-mix(in srgb, var(--accent) 15%, transparent);
    stroke: var(--accent);
    stroke-width: 2px;
    stroke-dasharray: 5 4;
  }
</style>
