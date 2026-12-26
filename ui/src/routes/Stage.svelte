<script lang="ts">
  import { api, errorText } from '../lib/api.ts';
  import { onEvent } from '../lib/events.ts';
  import { isObject } from '../lib/guards.ts';
  import type { CameraKey, RecorderSettings } from '../lib/types.ts';
  import { cameraRects, clampCenter } from '../lib/geometry.ts';
  import { dragCamera, shapeAspect, wheelZoom } from '../lib/camera.ts';
  import { perFrame } from '../lib/editor.ts';
  import { LiveView } from '../lib/live.ts';
  import { isStagePhone, isStageTake, stageHasBubble, stageSettings, type StagePhone, type StageTake } from '../lib/capture.ts';
  import { linkApi } from '../lib/appinfo.ts';
  import Handles from '../components/Handles.svelte';
  import PhoneBubbleLabel from '../components/PhoneBubbleLabel.svelte';

  let canvas: HTMLCanvasElement | undefined = $state();
  let frame = $state({ w: 0, h: 0 });
  let native = $state(false);
  let key = $state<CameraKey | null>(null);
  let cornerCamera = $state(false);
  let phone = $state<StagePhone | null>(null);
  let saved: RecorderSettings | null = null;
  /** The recording's own phone camera while one starts or records (ADR-089). */
  let take: StageTake | null = null;
  const shown = () => (saved ? stageSettings(saved, take) : null);

  /** The bubble follows what is recorded; a phone camera (ADR-088) shows its name until the renderer says more. */
  function follow() {
    const st = shown();
    if (!st) return;
    cornerCamera = stageHasBubble(st);
    if (!st.phone_camera || !cornerCamera) {
      phone = null;
      return;
    }
    if (phone) return;
    const id = st.phone_camera;
    linkApi
      .captures()
      .then((c) => {
        const name = (c.devices ?? []).find((d) => d.id === id)?.name;
        if (!phone && shown()?.phone_camera === id) phone = { name: name ?? 'iPhone', picture: false, lost: false };
      })
      .catch(() => undefined);
  }
  let error = $state<string | null>(null);
  let drag: { corner: [number, number] | null; x: number; y: number; start: CameraKey } | null = null;

  let view = $state({ w: window.innerWidth, h: window.innerHeight });
  const css = $derived.by(() => {
    if (frame.w === 0 || frame.h === 0) return { w: 0, h: 0 };
    const k = Math.min(view.w / frame.w, view.h / frame.h);
    return { w: frame.w * k, h: frame.h * k };
  });
  const rect = $derived(
    key && css.w > 0 ? cameraRects(css, { w: 1, h: 1 }, shapeAspect(key.shape), poseOf(key)).dst : null,
  );

  function poseOf(k: CameraKey) {
    return { center: k.center_norm, size: k.size_norm, zoom: k.zoom, pan: k.pan_norm, radius: k.shape === 'circle' ? 1 : k.corner_radius };
  }

  async function load() {
    try {
      const [st, ps] = await Promise.all([api.getSettings(), api.previewState().catch(() => null)]);
      key = st.camera_key;
      saved = st;
      take = isStageTake(ps?.take ?? null) ? (ps?.take ?? null) : null;
      follow();
    } catch (e) {
      error = errorText(e);
    }
  }

  $effect(() => {
    if (!canvas) return;
    const stream = new LiveView(canvas, 'stage', (w, h, n) => {
      if (w !== frame.w || h !== frame.h) frame = { w, h };
      native = n;
    });
    load();
    const off = onEvent('settings-changed', isObject, (s) => {
      const st = s as unknown as RecorderSettings;
      saved = st;
      follow();
      if (!drag && !saveTimer) key = st.camera_key;
    });
    const offPhone = onEvent('stage-phone', isStagePhone, (p) => (phone = p));
    const offTake = onEvent('stage-take', isStageTake, (t) => {
      take = t;
      follow();
    });
    const onResize = () => (view = { w: window.innerWidth, h: window.innerHeight });
    window.addEventListener('resize', onResize);
    return () => {
      stream.stop();
      off();
      offPhone();
      offTake();
      window.removeEventListener('resize', onResize);
    };
  });

  function push(last: boolean) {
    if (key) api.cameraKeyLive($state.snapshot(key) as CameraKey, last).catch((e) => (error = errorText(e)));
  }
  const frames = perFrame(push);

  function live(next: CameraKey) {
    key = next;
    frames.push(false);
  }

  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  function saveSoon() {
    clearTimeout(saveTimer);
    saveTimer = setTimeout(save, 300);
  }

  async function save() {
    clearTimeout(saveTimer);
    saveTimer = undefined;
    if (!key) return;
    const mine = $state.snapshot(key) as CameraKey;
    try {
      const s = await api.getSettings();
      await api.setSettings({ ...s, camera_key: mine });
    } catch (e) {
      error = errorText(e);
    }
  }

  function down(e: PointerEvent, corner: [number, number] | null) {
    if (e.button !== 0 || !key) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    drag = { corner, x: e.clientX, y: e.clientY, start: $state.snapshot(key) as CameraKey };
  }

  function move(e: PointerEvent) {
    if (!drag || !key || css.w === 0) return;
    live({ ...key, ...dragCamera(drag.start, drag.corner, e.clientX - drag.x, e.clientY - drag.y, css, frame) });
  }

  function up() {
    if (!drag) return;
    drag = null;
    push(true);
    save();
  }

  function onwheel(e: WheelEvent) {
    if (!key) return;
    e.preventDefault();
    live({ ...key, zoom: wheelZoom(key.zoom, e.deltaY) });
    saveSoon();
  }

  const NUDGE: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

  function onkeydown(e: KeyboardEvent) {
    const d = NUDGE[e.key];
    if (!d || !key || !cornerCamera || frame.w === 0 || e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    const px = (e.shiftKey ? 0.025 : 0.005) * Math.min(frame.w, frame.h);
    const c = { x: key.center_norm.x + (d[0] * px) / frame.w, y: key.center_norm.y + (d[1] * px) / frame.h };
    live({ ...key, center_norm: clampCenter({ w: frame.w, h: frame.h }, shapeAspect(key.shape), key.size_norm, c) });
    saveSoon();
  }
</script>

<svelte:window onpointermove={move} onpointerup={up} onpointercancel={up} {onkeydown} />

<div class={['stage window', { native }]}>
  <div class="frame" style:width="{css.w}px" style:height="{css.h}px">
    <canvas bind:this={canvas} style:width="{css.w}px" style:height="{css.h}px"></canvas>
    {#if rect && key?.visible && cornerCamera}
      <div
        class={['cam', { round: key.shape === 'circle' }]}
        style:left="{rect.x}px"
        style:top="{rect.y}px"
        style:width="{rect.w}px"
        style:height="{rect.h}px"
        role="presentation"
        onpointerdown={(e) => down(e, null)}
        {onwheel}
      >
        <PhoneBubbleLabel {phone} />
        <Handles ondown={down} />
      </div>
    {/if}
  </div>
  {#if frame.w === 0}<p class="muted hint">Starting the preview…</p>{/if}
  {#if error}<p class="warn err" role="alert">{error}</p>{/if}
</div>

<style>
  .stage {
    position: fixed;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: #111;
    overflow: hidden;
  }
  .stage.native {
    background: transparent;
  }
  .native canvas {
    visibility: hidden;
  }
  .frame {
    position: relative;
  }
  canvas {
    display: block;
  }
  .cam {
    position: absolute;
    cursor: grab;
    outline: 1px dashed rgba(255, 255, 255, 0.6);
  }
  .cam.round {
    border-radius: 50%;
  }
  .hint {
    position: absolute;
  }
  .err {
    position: absolute;
    left: 8px;
    bottom: 8px;
  }
</style>
