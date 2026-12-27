<script lang="ts">
  import { RAMP, RAMPS, addPoint, movePoint, removePoint, sameRamp, type Ramp } from '../../lib/effects.ts';
  import { perFrame } from '../../lib/editor.ts';

  let {
    ramp,
    speed,
    at = null,
    onchange,
    onseal,
  }: {
    ramp: Ramp | null;
    /** The clip's average speed, which a new curve starts from. */
    speed: number;
    /** Where the playhead is in the clip, 0 to 1. */
    at?: number | null;
    onchange: (ramp: Ramp | null, coalesce?: string) => void;
    onseal: () => void;
  } = $props();

  const W = 288;
  const H = 112;
  const PAD = 10;
  const LINES = [0.25, 0.5, 1, 2, 4, 8];
  const span = Math.log(RAMP.max / RAMP.min);
  const x = (u: number) => PAD + u * (W - PAD * 2);
  const y = (v: number) => PAD + (1 - Math.log(v / RAMP.min) / span) * (H - PAD * 2);
  const u = (px: number) => (px - PAD) / (W - PAD * 2);
  const v = (py: number) => RAMP.min * Math.exp((1 - (py - PAD) / (H - PAD * 2)) * span);

  let svg: SVGSVGElement | undefined = $state();
  let picked = $state<number | null>(null);
  const preset = $derived(ramp ? (RAMPS.find((r) => sameRamp(r, ramp))?.id ?? 'own') : 'none');
  const curve = $derived.by(() => {
    if (!ramp) return '';
    // Between two points the speed changes evenly, which bends on this scale.
    const p = ramp.points;
    const out: string[] = [];
    for (let i = 1; i < p.length; i++) {
      for (let s = i === 1 ? 0 : 1; s <= 12; s++) {
        const t = s / 12;
        out.push(`${x(p[i - 1].at + (p[i].at - p[i - 1].at) * t)},${y(p[i - 1].speed + (p[i].speed - p[i - 1].speed) * t)}`);
      }
    }
    return out.join(' ');
  });

  function choose(id: string) {
    picked = null;
    if (id === 'none') onchange(null);
    else if (id === 'own') onchange({ points: [{ at: 0, speed }, { at: 0.5, speed: Math.min(speed * 2, RAMP.max) }, { at: 1, speed }] });
    else onchange({ points: RAMPS.find((r) => r.id === id)!.points.map((p) => ({ ...p })) });
  }

  let drag: { i: number; from: Ramp } | null = null;
  const frames = perFrame<Ramp>((r) => onchange(r, 'ramp-drag'));
  const place = (e: PointerEvent | MouseEvent) => {
    const r = svg!.getBoundingClientRect();
    return { at: u(e.clientX - r.left), speed: v(e.clientY - r.top) };
  };

  function down(e: PointerEvent, i: number) {
    if (e.button !== 0 || !ramp) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    (e.currentTarget as SVGElement).focus();
    picked = i;
    drag = { i, from: $state.snapshot(ramp) as Ramp };
  }
  function add(e: MouseEvent) {
    if (!ramp) return;
    const p = place(e);
    const made = addPoint($state.snapshot(ramp) as Ramp, p.at, p.speed);
    if (!made) return;
    picked = made.index;
    onchange(made.ramp);
  }
  function move(e: PointerEvent) {
    if (!drag) return;
    const p = place(e);
    frames.push(movePoint(drag.from, drag.i, p.at, p.speed));
  }
  function up() {
    if (!drag) return;
    drag = null;
    frames.flush();
    onseal();
  }
  function remove(i: number) {
    if (!ramp) return;
    onchange(removePoint(ramp, i));
    picked = null;
  }
  function keyed(e: KeyboardEvent, i: number) {
    if (!ramp) return;
    const p = ramp.points[i];
    const by: Record<string, [number, number]> = { ArrowLeft: [p.at - 0.02, p.speed], ArrowRight: [p.at + 0.02, p.speed], ArrowUp: [p.at, p.speed * 1.1], ArrowDown: [p.at, p.speed / 1.1] };
    const del = e.key === 'Backspace' || e.key === 'Delete';
    if (!del && !by[e.key]) return;
    e.preventDefault();
    e.stopPropagation();
    if (del) remove(i);
    else onchange(movePoint(ramp, i, ...by[e.key]), 'ramp-key');
  }
</script>

<svelte:window onpointermove={move} onpointerup={up} onpointercancel={up} />

<div class="group">
  <div class="grow">
    <span class="glabel">Curve</span>
    <span class="gcontrol">
      <select aria-label="Speed curve" value={preset} onchange={(e) => choose(e.currentTarget.value)}>
        <option value="none">None</option>
        {#each RAMPS as r (r.id)}<option value={r.id}>{r.name}</option>{/each}
        <option value="own">Your Own</option>
      </select>
    </span>
  </div>
  {#if ramp}
    <div class="grow stack">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <svg bind:this={svg} width={W} height={H} viewBox="0 0 {W} {H}" ondblclick={add}>
        {#each LINES as l (l)}
          <line class={['line', { one: l === 1 }]} x1={PAD} x2={W - PAD} y1={y(l)} y2={y(l)} />
          <text class="mark" x={PAD + 2} y={y(l) - 2}>{l}×</text>
        {/each}
        {#if at !== null}<line class="now" x1={x(at)} x2={x(at)} y1="0" y2={H} />{/if}
        <polyline class="curve" points={curve} />
        {#each ramp.points as p, i (i)}
          <circle
            class={['point', { on: picked === i }]}
            cx={x(p.at)}
            cy={y(p.speed)}
            r="5.5"
            role="slider"
            tabindex="0"
            aria-label="Point {i + 1}"
            aria-valuenow={p.speed}
            aria-valuetext="{p.speed.toFixed(2)} times the speed at {Math.round(p.at * 100)}% of the clip"
            onpointerdown={(e) => down(e, i)}
            onfocus={() => (picked = i)}
            onkeydown={(e) => keyed(e, i)}
          />
        {/each}
      </svg>
      <span class="under">
        <span class="caption muted tnum">
          {#if picked !== null && ramp.points[picked]}{ramp.points[picked].speed.toFixed(2)}× here{:else}{speed.toFixed(2)}× on average{/if}
        </span>
        <button class="plain" disabled={picked === null || picked === 0 || picked === ramp.points.length - 1} onclick={() => picked !== null && remove(picked)}>Delete Point</button>
      </span>
    </div>
  {/if}
</div>
{#if ramp}<p class="caption muted note">Drag the points, and double-click the curve to add one. Voices keep their pitch.</p>{/if}

<style>
  svg {
    display: block;
    align-self: center;
    border-radius: 6px;
    background: var(--fill);
    touch-action: none;
  }
  .line {
    stroke: var(--separator);
    stroke-width: 1px;
  }
  .line.one {
    stroke: var(--label-3);
  }
  .mark {
    font-size: 8px;
    fill: var(--label-3);
  }
  .now {
    stroke: var(--red);
    stroke-width: 1px;
  }
  .curve {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2px;
    stroke-linejoin: round;
  }
  .point {
    fill: #fff;
    stroke: var(--accent);
    stroke-width: 2px;
    cursor: move;
  }
  .point.on {
    fill: var(--accent);
  }
  .point:focus-visible {
    outline: none;
    stroke-width: 3.5px;
  }
  .under {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .note {
    padding: 0 4px;
  }
</style>
