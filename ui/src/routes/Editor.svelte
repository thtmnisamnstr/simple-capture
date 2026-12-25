<script lang="ts">
  import { hostOs, kbd, revealLabel, scUrl } from '../lib/format.ts';
  import { api, errorText } from '../lib/api.ts';
  import { onEvent } from '../lib/events.ts';
  import { isExportProgress, isExportState, isObject } from '../lib/guards.ts';
  import {
    NS,
    blurLabel,
    dragRect,
    drawLabel,
    drawnShape,
    DRAW_WIDTH,
    drawnRect,
    editor,
    formatTime,
    keyAt,
    locate,
    newRedaction,
    newSpan,
    newZoom,
    panZoom,
    zoomAt,
    zoomLabel,
    onTimeline,
    overlayAt,
    takeIds,
    dragSound,
    soundLen,
    voiceName,
    voiceTracks,
    type Sound,
    recSpan,
    spanClip,
    isHold,
    HOLD_DEFAULT_NS,
    starts,
    undoSteps,
    perFrame,
    markerJump,
    type TimelineMarker,
    type Suggestion,
    type Chapters,
    type Marker,
    type Redaction,
    type Zoom,
    type Annotation,
    type DrawKind,
    type Doc,
    type DocUpdate,
    type EditOp,
    type EditorFrame,
    type EditorState,
  } from '../lib/editor.ts';
  import { CAMERA_SIZE_MAX, CAMERA_SIZE_MIN, CAMERA_ZOOM_MAX, clampCenter, shapeSize, snapCenter } from '../lib/geometry.ts';
  import { shapeAspect } from '../lib/camera.ts';
  import { LiveView } from '../lib/live.ts';
  import { hashParams } from '../lib/router.ts';
  import { keyCommand, menuCommand, type EditorCommand } from '../lib/editorkeys.ts';
  import type { CameraKey, ExportProgressDto, ExportStateDto } from '../lib/types.ts';
  import Icon from '../components/Icon.svelte';
  import Timeline, { type ItemLane, type Thumbs } from '../components/editor/Timeline.svelte';
  import DrawOverlay from '../components/editor/DrawOverlay.svelte';
  import Inspector from '../components/editor/Inspector.svelte';
  import ExportSheet from '../components/editor/ExportSheet.svelte';
  import MarkersPanel from '../components/editor/MarkersPanel.svelte';
  import VersionsPanel from '../components/editor/VersionsPanel.svelte';
  import SensitivePanel from '../components/editor/SensitivePanel.svelte';
  import SilencePanel from '../components/editor/SilencePanel.svelte';
  import CaptionsPanel from '../components/editor/CaptionsPanel.svelte';
  import { autoText, CAPTIONS_BUTTON, type CaptionsAuto } from '../lib/captions.ts';
  import CameraTakePanel from '../components/editor/CameraTakePanel.svelte';
  import KeptTake from '../components/editor/KeptTake.svelte';
  import PhoneBubbleLabel from '../components/PhoneBubbleLabel.svelte';
  import { SHARE, appApi, folderName, linkApi, shareAt, type LinkCaptures } from '../lib/appinfo.ts';
  import { bannerFor, waitingFor } from '../lib/capture.ts';
  import {
    fontFaceCss,
    newTextItem, newKeysItem,
    plainCopy,
    rememberStyle,
    snapAngle,
    snapPos,
    type FontInfo,
    type TextItemFull,
    type TextStyle,
  } from '../lib/text.ts';
  import { hexToRgba } from '../lib/backgrounds.ts';
  import type { PointF, Rgba } from '../lib/types.ts';

  let st = $state<EditorState | null>(null);
  let doc = $state<Doc | null>(null);
  let markers = $state<TimelineMarker[]>([]);
  let chapters = $state<Chapters>({ text: '', youtube: false });
  async function answerOffer(take: boolean) {
    await (take ? editor.takeOffer() : editor.dropOffer()).catch((e) => (error = String(e)));
    if (st) st.offer = null;
  }

  let looked = $state<Suggestion | null>(null);
  let newMarker = $state<string | null>(null);
  let revision = $state(0);
  let canUndo = $state(false);
  let canRedo = $state(false);
  let playhead = $state(0);
  let playing = $state(false);
  let selected = $state<string[]>([]);
  let range = $state<[number, number] | null>(null);
  let clipboardNs = $state(0);
  let frame = $state<EditorFrame | null>(null);
  let thumbs = $state<Thumbs | null>(null);
  let cameraThumbs = $state<Thumbs | null>(null);
  let timelineH = $state(150);
  let peaks = $state<Uint8Array | null>(null);
  let micPeaks = $state<Uint8Array | null>(null);
  let systemPeaks = $state<Uint8Array | null>(null);
  let pxPerSec = $state(40);
  let fitted = false;
  const initial = hashParams(window.location.hash);
  let tab = $state<'clip' | 'text' | 'draw' | 'blur' | 'zoom' | 'camera' | 'audio' | 'frame'>((initial.get('tab') as 'clip') ?? 'clip');
  let selectedText = $state<string | null>(initial.get('text'));
  let fonts = $state<FontInfo[]>([]);
  let systemFonts = $state<string[]>([]);
  let textClipboard: TextItemFull | null = null;
  let lastStyle: TextStyle | undefined;
  let guides = $state<{ x: number | null; y: number | null }>({ x: null, y: null });
  let editingText = $state<string | null>(null);
  let error = $state<string | null>(null);
  let capture = $state<LinkCaptures | null>(null);
  const captureBanner = $derived(bannerFor(waitingFor(capture, st?.project_dir)));
  let reloading = $state(false);

  /** "<iPhone>'s recording is ready — Reload": saves, adds it, reopens (ADR-086). */
  async function reloadCapture() {
    if (!st || reloading) return;
    reloading = true;
    try {
      await linkApi.captureReload(st.project_dir);
    } catch (e) {
      error = errorText(e);
    } finally {
      reloading = false;
    }
  }
  let titleDraft = $state<string | null>(null);
  let panel = $state<'silences' | 'sensitive' | 'versions' | 'markers' | 'captions' | 'camera' | 'voice' | null>(null);
  const mac = hostOs() === 'macos';
  let takeBusy = $state(false);
  let autoCaptions = $state<string | null>(null);
  let takeThumbs = $state<Record<string, Thumbs>>({});
  let takePeaks = $state<Record<string, Uint8Array>>({});
  type ItemKind = 'blur' | 'zoom' | 'draw' | 'voice';
  let selectedItem = $state<{ kind: ItemKind; id: string } | null>(null);
  const selectedBlur = $derived(selectedItem?.kind === 'blur' ? selectedItem.id : null);
  const selectedDraw = $derived(selectedItem?.kind === 'draw' ? selectedItem.id : null);
  const selectedVoice = $derived(selectedItem?.kind === 'voice' ? selectedItem.id : null);
  const selectedZoom = $derived(selectedItem?.kind === 'zoom' ? selectedItem.id : null);
  /** Draw Box is armed: the next drag on the preview's screen picture draws a blur box. */
  let drawingBlur = $state(false);
  let drawDrag = $state<{ x0: number; y0: number; x1: number; y1: number } | null>(null);
  let silenceMarks = $state<[number, number][]>([]);

  function focusSelect(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  function commitTitle() {
    const t = titleDraft?.trim();
    titleDraft = null;
    if (!st || !t || t === st.title) return;
    const prev = st.title;
    const dir = st.project_dir;
    st.title = t;
    editor
      .rename(t)
      .catch(() => appApi.rename(folderName(dir), t))
      .catch((e) => {
        if (st) st.title = prev;
        error = errorText(e);
      });
  }
  let toast = $state<string | null>(null);
  let exportJob = $state<string | null>(null);
  let exportProgress = $state<ExportProgressDto | null>(null);
  let exportState = $state<ExportStateDto | null>(null);
  let exportSheet = $state(initial.get('export') === '1');
  let previewEl: HTMLDivElement | undefined = $state();
  let liveCanvas: HTMLCanvasElement | undefined = $state();
  let timelineEl: HTMLDivElement | undefined = $state();

  const clips = $derived(doc?.edl.clips ?? []);
  const st0 = $derived(starts(clips));
  const duration = $derived(st0[st0.length - 1] ?? 0);
  const fps = $derived(st?.fps ?? 30);
  const takes = $derived(st ? takeIds(st.tracks) : []);
  const sounds = $derived(doc?.sounds ?? []);
  const voices = $derived(voiceTracks(st?.tracks ?? [], sounds));
  const overlay = $derived(doc && st ? overlayAt(doc, st.tracks, Math.min(playhead, duration - 1), frame?.camera_overlay) : null);
  const hasCamera = $derived(!!doc?.camera_layout.overlays.length);
  const linked = $derived(!doc?.camera_edl);
  const camClips = $derived(doc?.camera_edl?.clips ?? clips);
  const recNs = $derived(frame?.rec_ns ?? locate(clips, st0, Math.min(playhead, duration - 1))?.rec_ns ?? 0);
  const camRecNs = $derived(
    linked ? recNs : (frame?.camera_rec_ns ?? locate(camClips, starts(camClips), Math.min(playhead, duration - 1))?.rec_ns ?? recNs),
  );
  const trackOf = (id: string) => (!linked && doc?.camera_edl?.clips.some((c) => c.id === id) ? 'camera' : 'screen');
  const textItems = $derived((doc?.text ?? []) as unknown as TextItemFull[]);
  const textSel = $derived(textItems.find((t) => t.id === selectedText) ?? null);
  const textQuad = $derived(frame?.text?.find((t) => t.id === selectedText) ?? null);
  const exporting = $derived(!!exportJob && !!exportState && ['preparing', 'rendering', 'finalizing'].includes(exportState.state));
  const pct = $derived(exportProgress && exportProgress.frames_total > 0 ? Math.round((exportProgress.frames_done / exportProgress.frames_total) * 100) : 0);

  function absorb(u: DocUpdate) {
    if (u.revision !== undefined && u.revision < revision) return;
    // An edit's answer and its event bring the same document.
    if (!doc || u.revision === undefined || u.revision > revision) {
      if (u.doc) doc = u.doc;
      if (u.markers) markers = u.markers;
      if (u.chapters) chapters = u.chapters;
    }
    if (u.revision !== undefined) revision = u.revision;
    if (u.can_undo !== undefined) canUndo = u.can_undo;
    if (u.can_redo !== undefined) canRedo = u.can_redo;
    if (u.playhead_tl_ns !== undefined && !playing) playhead = u.playhead_tl_ns;
    if (u.clipboard_ns !== undefined) clipboardNs = u.clipboard_ns;
    if (doc) selected = selected.filter((id) => [...doc!.edl.clips, ...(doc!.camera_edl?.clips ?? [])].some((c) => c.id === id));
  }

  async function run<T>(p: Promise<T>): Promise<T | null> {
    error = null;
    try {
      return await p;
    } catch (e) {
      error = errorText(e);
      return null;
    }
  }

  const steps = undoSteps(editor.seal);

  async function edit(op: EditOp, coalesce?: string) {
    const u = await run(steps.track(editor.edit(op, coalesce)));
    if (u) absorb(u);
  }

  const selectionKey = $derived(`${selected.join(',')}|${selectedText ?? ''}|${selectedItem?.id ?? ''}`);
  $effect(() => {
    void selectionKey;
    void steps.seal();
  });

  async function load() {
    const s = await run(editor.state());
    if (!s) return;
    const sameProject = st?.project_dir === s.project_dir;
    st = s;
    if (hostOs() === 'macos') {
      linkApi
        .captures()
        .then((c) => (capture = c))
        .catch(() => undefined);
    }
    doc = s.doc;
    markers = s.markers ?? [];
    chapters = s.chapters ?? { text: '', youtube: false };
    revision = s.revision;
    canUndo = s.can_undo;
    canRedo = s.can_redo;
    if (!scrubbing) playhead = s.playhead_tl_ns;
    playing = s.playing;
    clipboardNs = s.clipboard_ns;
    sendRect();
    if (sameProject) {
      void loadPeaks();
      return;
    }
    selected = [];
    range = null;
    thumbs = null;
    cameraThumbs = null;
    takeThumbs = {};
    takePeaks = {};
    peaks = null;
    micPeaks = null;
    systemPeaks = null;
    fitted = false;
    frame = null;
  }

  function fitZoom() {
    if (!timelineEl || duration <= 0) return;
    pxPerSec = Math.min(Math.max((timelineEl.clientWidth - 124) / (duration / NS), 2), 400);
    fitted = true;
  }

  $effect(() => {
    if (!fitted && duration > 0 && timelineEl) fitZoom();
  });

  function sendRect() {
    if (!previewEl) return;
    const r = previewEl.getBoundingClientRect();
    void editor.rect({ x: r.left, y: r.top, w: r.width, h: r.height }).catch(() => {});
  }

  async function loadPeaks() {
    const base = scUrl('peaks');
    const get = async (kind: string) => {
      try {
        const r = await fetch(`${base}/${kind}`, { cache: 'no-store' });
        return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
      } catch {
        return null;
      }
    };
    [peaks, micPeaks, systemPeaks] = await Promise.all([get('v1'), get('mic'), get('system')]);
    const got = await Promise.all([...takes, ...voices.map((v) => v.id)].map(async (t) => [t, await get(`take-${encodeURIComponent(t)}`)] as const));
    const next: Record<string, Uint8Array> = {};
    for (const [t, p] of got) if (p) next[t] = p;
    takePeaks = next;
  }

  $effect(() => {
    const offs = [
      onEvent('editor-doc', isObject, (u) => absorb(u as unknown as DocUpdate)),
      onEvent('editor-playhead', isObject, (p) => {
        const v = p as { tl_ns: number; playing: boolean };
        playing = v.playing;
        if (!scrubbing) playhead = v.tl_ns;
      }),
      onEvent('editor-frame', isObject, (f) => (frame = f as unknown as EditorFrame)),
      onEvent('editor-media', isObject, (m) => {
        type Ready = { step_ms: number; count: number; w: number; h: number; ready: number[] };
        const v = m as { peaks?: boolean; thumbs?: Ready; camera_thumbs?: Ready; take_thumbs?: Ready & { take: string } };
        if (v.peaks) void loadPeaks();
        const merge = (had: Thumbs | null, t: Ready): Thumbs => {
          const ready = had && had.step_ms === t.step_ms ? new Set(had.ready) : new Set<number>();
          for (const i of t.ready) ready.add(i);
          return { step_ms: t.step_ms, count: t.count, w: t.w, h: t.h, ready };
        };
        if (v.thumbs) thumbs = merge(thumbs, v.thumbs);
        if (v.camera_thumbs) cameraThumbs = merge(cameraThumbs, v.camera_thumbs);
        if (v.take_thumbs) takeThumbs = { ...takeThumbs, [v.take_thumbs.take]: merge(takeThumbs[v.take_thumbs.take] ?? null, v.take_thumbs) };
      }),
      onEvent('editor-open', isObject, (o) => {
        revision = -1;
        if (o.project_dir !== st?.project_dir) {
          panel = null;
          looked = null;
          newMarker = null;
          silenceMarks = [];
          exportSheet = false;
          autoCaptions = null;
        }
        void load();
      }),
      onEvent('capture-changed', isObject, (c) => (capture = c as LinkCaptures)),
      onEvent('captions-auto', isObject, (c) => {
        const a = c as unknown as CaptionsAuto;
        if (a.project_dir !== st?.project_dir) return;
        autoCaptions = a.state === 'making' ? autoText(a) : null;
        if (a.state === 'done') toast = autoText(a);
        if (a.state === 'failed') error = autoText(a);
      }),
      onEvent('project-renamed', isObject, (r) => {
        if (st && (r.from === st.project_dir || r.to === st.project_dir) && typeof r.title === 'string') st.title = r.title;
      }),
      onEvent('editor-export-sheet', isObject, () => (exportSheet = true)),
      onEvent('editor-command', isObject, (p) => {
        const cmd = menuCommand(p);
        if (cmd && !exportSheet) commands[cmd]();
      }),
      onEvent('export-progress', isExportProgress, (p) => {
        if (p.id === exportJob) exportProgress = p;
      }),
      onEvent('export-state', isExportState, (s) => {
        if (s.id !== exportJob) return;
        exportState = s;
        if (s.state === 'done') toast = s.path;
        if (s.state === 'failed') error = s.error;
      }),
    ];
    void load();
    void editor
      .fonts()
      .then((f) => {
        fonts = f.bundled;
        systemFonts = f.system;
        const base = scUrl('font');
        const style = document.createElement('style');
        style.textContent = fontFaceCss(f.bundled, base);
        document.head.appendChild(style);
      })
      .catch(() => {});
    const ro = new ResizeObserver(() => sendRect());
    if (previewEl) ro.observe(previewEl);
    const onResize = () => sendRect();
    window.addEventListener('resize', onResize);
    const onFocus = () => void load();
    window.addEventListener('focus', onFocus);
    return () => {
      offs.forEach((f) => f());
      ro.disconnect();
      window.removeEventListener('resize', onResize);
      window.removeEventListener('focus', onFocus);
    };
  });

  $effect(() => {
    if (!liveCanvas) return;
    const v = new LiveView(liveCanvas, 'editor', () => {});
    return () => v.stop();
  });

  let scrubbing = false;
  let seekQueued: number | null = null;
  function seek(t: number, done: boolean) {
    scrubbing = !done;
    playhead = Math.min(Math.max(t, 0), duration);
    if (seekQueued === null) {
      seekQueued = requestAnimationFrame(() => {
        seekQueued = null;
        void editor.seek(playhead).catch(() => {});
      });
    }
  }

  async function togglePlay() {
    if (shuttleRate !== 0) {
      stopShuttle();
      seek(playhead, true);
      return;
    }
    const r = await run(playing ? editor.pause() : editor.play(playhead));
    if (r) {
      playing = r.playing;
      playhead = r.playhead_tl_ns;
    }
  }

  let snapping = $state(readSnapping());

  function readSnapping(): boolean {
    try {
      return localStorage.getItem('sc.editor.snapping') !== '0';
    } catch {
      return true;
    }
  }

  function toggleSnapping() {
    snapping = !snapping;
    try {
      localStorage.setItem('sc.editor.snapping', snapping ? '1' : '0');
    } catch {
      /* only remembered when storage works */
    }
  }

  let shuttleRate = $state(0);
  let shuttleTimer: ReturnType<typeof setInterval> | undefined;

  function stopShuttle() {
    clearInterval(shuttleTimer);
    shuttleTimer = undefined;
    shuttleRate = 0;
  }

  /** J/K/L: L plays (again for 2× and 4×), J the same backwards, K stops. Only 1× forward
   * plays sound; the others step the picture silently. */
  async function shuttle(dir: -1 | 0 | 1) {
    const current = shuttleRate !== 0 ? shuttleRate : playing ? 1 : 0;
    const next = dir === 0 ? 0 : Math.sign(current) === dir ? Math.min(Math.abs(current) * 2, 4) * dir : dir;
    clearInterval(shuttleTimer);
    shuttleTimer = undefined;
    if (next === 1) {
      shuttleRate = 0;
      if (!playing) await togglePlay();
      return;
    }
    if (playing) await togglePlay();
    shuttleRate = next;
    if (next === 0) {
      seek(playhead, true);
      return;
    }
    let last = performance.now();
    shuttleTimer = setInterval(() => {
      const now = performance.now();
      const t = playhead + (now - last) * 1e6 * next;
      last = now;
      if (t <= 0 || t >= duration) {
        seek(t, true);
        stopShuttle();
        return;
      }
      seek(t, false);
    }, 66);
  }

  function stepFrames(n: number) {
    if (playing) void editor.pause();
    seek(playhead + (n * NS) / fps, true);
  }

  function jumpCut(dir: 1 | -1) {
    const cuts = [...st0, duration];
    const eps = NS / fps / 2;
    const next = dir > 0 ? cuts.find((c) => c > playhead + eps) : [...cuts].reverse().find((c) => c < playhead - eps);
    if (next !== undefined) seek(next, true);
  }

  function jumpMarker(dir: 1 | -1) {
    const next = markerJump(markers, playhead, dir, NS / fps / 2);
    if (next !== null) seek(next, true);
  }

  async function addMarker() {
    if (!doc || playhead >= duration) return;
    const at = locate(clips, st0, playhead);
    if (!at || clips[at.index].hidden) {
      error = 'A marker needs a place where the screen shows.';
      return;
    }
    const id = crypto.randomUUID();
    await edit({ op: 'upsert_marker', marker: { id, t_rec_ns: Math.round(at.rec_ns), label: null } });
    if (error) return;
    openPanel('markers');
    newMarker = id;
  }

  function renameMarker(id: string, label: string) {
    const marker = doc?.markers?.find((m: Marker) => m.id === id);
    if (marker) void edit({ op: 'upsert_marker', marker: { ...marker, label } });
  }

  const exportRange = $derived.by<[number, number] | null>(() => {
    if (!range) return null;
    const [a, b] = [Math.round(Math.min(...range)), Math.round(Math.max(...range))];
    return b > a ? [a, b] : null;
  });

  async function saveFrame() {
    if (!doc) return;
    if (playing) void editor.pause();
    const file = await run(editor.exportFrame(Math.round(playhead)));
    if (file) toast = file;
  }

  const selection = () =>
    range && Math.abs(range[1] - range[0]) > 0
      ? { a_tl_ns: Math.min(...range), b_tl_ns: Math.max(...range) }
      : selected.length
        ? { ids: selected }
        : null;

  async function deleteSelection() {
    const s = selection();
    if (!s) return;
    if (s.ids) await edit({ op: 'delete_clips', ids: s.ids });
    else await edit({ op: 'delete_range', a_tl_ns: s.a_tl_ns!, b_tl_ns: s.b_tl_ns! });
    if (s.a_tl_ns !== undefined) seek(s.a_tl_ns, true);
    range = null;
  }

  async function copy(cut: boolean) {
    const s = selection();
    if (!s) return;
    const u = await run(cut ? editor.cut(s) : editor.copy(s));
    if (u) {
      absorb(u);
      if (cut) range = null;
      toast = cut ? 'Cut' : 'Copied';
    }
  }

  async function paste() {
    const u = await run(editor.paste(playhead));
    if (u) absorb(u);
  }

  async function undo() {
    const u = await run(editor.undo());
    if (u) absorb(u);
  }

  async function redo() {
    const u = await run(editor.redo());
    if (u) absorb(u);
  }

  function openPanel(next: typeof panel) {
    if (takeBusy) return;
    panel = next;
    newMarker = null;
    silenceMarks = [];
    looked = null;
  }

  function split() {
    const at = Math.round(playhead);
    const voice = sounds.find((s) => s.id === selectedVoice);
    if (voice && at > voice.start_tl_ns && at < voice.start_tl_ns + soundLen(voice)) {
      void edit({ op: 'split_sound', id: voice.id, at_tl_ns: at });
      return;
    }
    const tracks = new Set(selected.map(trackOf));
    const track = !linked && tracks.size === 1 ? [...tracks][0] : null;
    void edit({ op: 'split', at_tl_ns: at, track });
  }

  async function hold() {
    if (!doc) return;
    if (playing) void editor.pause();
    const at = Math.round(Math.min(Math.max(0, playhead), duration));
    await edit({ op: 'hold', at_tl_ns: at, len_ns: HOLD_DEFAULT_NS });
    if (error) return;
    const held = locate(clips, st0, Math.min(at, duration - 1));
    if (held && isHold(clips[held.index])) {
      selected = [clips[held.index].id];
      tab = 'clip';
    }
  }

  async function setLinked(next: boolean) {
    await edit({ op: 'set_linked', linked: next });
    if (!error) toast = next ? `Linked: the camera follows the screen again (${kbd('⌘Z')} to undo)` : 'Screen and camera can now be edited separately';
  }

  function duplicate() {
    if (selected.length) void edit({ op: 'duplicate', ids: selected });
  }

  function textChange(item: TextItemFull, coalesce?: string) {
    void edit({ op: 'upsert_text', item: item as never }, coalesce);
    lastStyle = plainCopy(item.style);
  }

  const textStart = () => Math.min(Math.max(0, playhead), Math.max(0, duration - 100_000_000));
  const addText = () => placeText(newTextItem(crypto.randomUUID(), textStart(), lastStyle));
  const addKeys = (keys: string) => placeText(newKeysItem(crypto.randomUUID(), textStart(), keys));

  function placeText(item: TextItemFull) {
    const at = item.start_tl_ns;
    item.end_tl_ns = Math.min(item.end_tl_ns, Math.max(duration, at + 100_000_000));
    void edit({ op: 'upsert_text', item: item as never });
    selectedText = item.id;
    tab = 'text';
    if (playing) void editor.pause();
  }

  function deleteText() {
    if (!selectedText) return;
    void edit({ op: 'delete_text', ids: [selectedText] });
    selectedText = null;
  }

  function pasteText(src: TextItemFull) {
    const len = src.end_tl_ns - src.start_tl_ns;
    const item = { ...plainCopy(src), id: crypto.randomUUID(), start_tl_ns: Math.round(playhead), end_tl_ns: Math.round(playhead + len) };
    void edit({ op: 'upsert_text', item: item as never });
    selectedText = item.id;
  }

  function orderText(dir: 1 | -1) {
    if (!textSel) return;
    const layers = textItems.filter((t) => t.id !== textSel.id).map((t) => t.layer);
    if (!layers.length) return;
    const layer = dir > 0 ? Math.max(...layers) + 1 : Math.min(...layers) - 1;
    if (layer === textSel.layer) return;
    textChange({ ...(plainCopy($state.snapshot(textSel)) as TextItemFull), layer });
  }

  function duplicateText() {
    if (!textSel) return;
    const len = textSel.end_tl_ns - textSel.start_tl_ns;
    const item = { ...plainCopy($state.snapshot(textSel) as TextItemFull), id: crypto.randomUUID(), start_tl_ns: textSel.end_tl_ns, end_tl_ns: textSel.end_tl_ns + len };
    void edit({ op: 'upsert_text', item: item as never });
    selectedText = item.id;
  }

  async function pickColor(): Promise<Rgba | null> {
    try {
      return (await editor.pickColor()) as Rgba | null;
    } catch {
      return null;
    }
  }

  function selectText(id: string) {
    selectedText = id;
    selectedItem = null;
    selected = [];
    tab = 'text';
    const it = textItems.find((t) => t.id === id);
    if (it && (playhead < it.start_tl_ns || playhead >= it.end_tl_ns)) seek(it.start_tl_ns + Math.min(500_000_000, (it.end_tl_ns - it.start_tl_ns) / 2), true);
  }

  type Box = { cx: number; cy: number; w: number; h: number; angle: number };
  function boxOf(q: [number, number][]): Box {
    const [a, b, , d] = q;
    const cx = (q[0][0] + q[2][0]) / 2;
    const cy = (q[0][1] + q[2][1]) / 2;
    return { cx, cy, w: Math.hypot(b[0] - a[0], b[1] - a[1]), h: Math.hypot(d[0] - a[0], d[1] - a[1]), angle: Math.atan2(b[1] - a[1], b[0] - a[0]) };
  }

  function inBox(bx: Box, x: number, y: number): boolean {
    const dx = x - bx.cx;
    const dy = y - bx.cy;
    const c = Math.cos(-bx.angle);
    const s = Math.sin(-bx.angle);
    const lx = dx * c - dy * s;
    const ly = dx * s + dy * c;
    return Math.abs(lx) <= bx.w / 2 + 6 && Math.abs(ly) <= bx.h / 2 + 6;
  }

  type TDrag = { kind: 'move' | 'scale' | 'rotate'; x: number; y: number; start: TextItemFull; box: Box };
  let tdrag: TDrag | null = null;

  function previewPoint(e: PointerEvent | MouseEvent): { x: number; y: number } | null {
    if (!frame) return null;
    return { x: e.clientX - frame.rect.x, y: e.clientY - frame.rect.y };
  }

  function onPreviewDown(e: PointerEvent) {
    if (e.button !== 0 || !frame?.text) return;
    const p = previewPoint(e);
    if (!p) return;
    const hit = [...frame.text].reverse().find((t) => inBox(boxOf(t.quad), p.x, p.y));
    if (hit) {
      if (hit.id !== selectedText) selectText(hit.id);
      startTextDrag(e, 'move', hit.id);
    } else {
      selectedText = null;
      selectedItem = null;
      editingText = null;
    }
  }

  function startTextDrag(e: PointerEvent, kind: TDrag['kind'], id = selectedText) {
    const it = textItems.find((t) => t.id === id);
    const q = frame?.text?.find((t) => t.id === id);
    const p = previewPoint(e);
    if (!it || !q || !p || playing) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    tdrag = { kind, x: p.x, y: p.y, start: $state.snapshot(it) as TextItemFull, box: boxOf(q.quad) };
  }

  function onTextMove(e: PointerEvent) {
    if (!tdrag || !frame) return;
    const p = previewPoint(e);
    if (!p) return;
    const s = tdrag.start;
    const r = frame.rect;
    if (tdrag.kind === 'move') {
      const nx = snapPos(s.transform.center_norm.x + (p.x - tdrag.x) / r.w, 8 / r.w);
      const ny = snapPos(s.transform.center_norm.y + (p.y - tdrag.y) / r.h, 8 / r.h);
      guides = { x: nx.guide, y: ny.guide };
      textChange({ ...s, transform: { ...s.transform, center_norm: { x: nx.v, y: ny.v } } }, 'text-move');
    } else if (tdrag.kind === 'scale') {
      const d0 = Math.hypot(tdrag.x - tdrag.box.cx, tdrag.y - tdrag.box.cy);
      const d1 = Math.hypot(p.x - tdrag.box.cx, p.y - tdrag.box.cy);
      const scale = Math.min(Math.max(s.transform.scale * (d1 / Math.max(d0, 1)), 0.2), 6);
      textChange({ ...s, transform: { ...s.transform, scale: Math.round(scale * 100) / 100 } }, 'text-scale');
    } else {
      const a0 = Math.atan2(tdrag.y - tdrag.box.cy, tdrag.x - tdrag.box.cx);
      const a1 = Math.atan2(p.y - tdrag.box.cy, p.x - tdrag.box.cx);
      const deg = snapAngle(s.transform.rotation_deg + ((a1 - a0) * 180) / Math.PI);
      textChange({ ...s, transform: { ...s.transform, rotation_deg: Math.round(deg * 10) / 10 } }, 'text-rot');
    }
  }

  function onTextUp() {
    if (!tdrag) return;
    tdrag = null;
    guides = { x: null, y: null };
    if (textSel) rememberStyle($state.snapshot(textSel.style) as TextStyle);
    void steps.seal();
  }

  function typing(e: KeyboardEvent): boolean {
    const t = e.target as HTMLElement | null;
    return !!t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable);
  }

  function onkeydown(e: KeyboardEvent) {
    if (exportSheet || (typing(e) && e.key !== 'Escape')) return;
    const mod = e.metaKey || e.ctrlKey;
    const k = e.key.toLowerCase();
    const handled = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (mod && k === 'z') return handled(), e.shiftKey ? void redo() : void undo();
    if (mod && k === 'c' && textSel) return handled(), (textClipboard = $state.snapshot(textSel) as TextItemFull);
    if (mod && k === 'x' && textSel) return handled(), (textClipboard = $state.snapshot(textSel) as TextItemFull), deleteText();
    if (mod && k === 'v' && textClipboard && !selected.length && !range) return handled(), pasteText(textClipboard);
    if (mod && k === 'd' && textSel) return handled(), duplicateText();
    if (mod && k === 'x') return handled(), void copy(true);
    if (mod && k === 'c') return handled(), void copy(false);
    if (mod && k === 'v') return handled(), void paste();
    if (mod && k === 'd') return handled(), duplicate();
    if (mod && k === 'a') return handled(), (selected = clips.map((c) => c.id));
    const cmd = keyCommand(e);
    if (!cmd) return;
    if (cmd !== 'clear') handled();
    commands[cmd]();
  }

  /** What each editor command does, from its key or from the Playback and Timeline menus. */
  const commands: Record<EditorCommand, () => void> = {
    play_pause: () => void togglePlay(),
    shuttle_back: () => void shuttle(-1),
    shuttle_stop: () => void shuttle(0),
    shuttle_forward: () => void shuttle(1),
    frame_back: () => stepFrames(-1),
    frame_forward: () => stepFrames(1),
    second_back: () => seek(playhead - NS, true),
    second_forward: () => seek(playhead + NS, true),
    previous_cut: () => jumpCut(-1),
    next_cut: () => jumpCut(1),
    previous_marker: () => jumpMarker(-1),
    next_marker: () => jumpMarker(1),
    start: () => seek(0, true),
    end: () => seek(duration, true),
    split: () => split(),
    hold: () => void hold(),
    delete: () => {
      if (selectedBlur && !selected.length && !range) deleteBlur();
      else if (selectedZoom && !selected.length && !range) deleteZoom();
      else if (selectedDraw && !selected.length && !range) deleteDraw();
      else if (selectedVoice && !selected.length && !range) deleteVoice();
      else if (selectedText && !selected.length && !range) deleteText();
      else void deleteSelection();
    },
    mark_in: () => (range = [playhead, range ? Math.max(range[1], playhead) : duration]),
    mark_out: () => (range = [range ? Math.min(range[0], playhead) : 0, playhead]),
    clear: () => {
      selected = [];
      range = null;
      selectedText = null;
      selectedItem = null;
      editingText = null;
      armDraw(false);
      armShape(null);
    },
    add_text: () => addText(),
    add_blur: () => addBlur(),
    add_zoom: () => addZoom(),
    add_marker: () => void addMarker(),
    draw: () => armShape(drawing ? null : lastShape),
    zoom_in: () => (pxPerSec = Math.min(pxPerSec * 1.4, 600)),
    zoom_out: () => (pxPerSec = Math.max(pxPerSec / 1.4, 2)),
    snapping: () => toggleSnapping(),
    save_frame: () => void saveFrame(),
    export: () => (exportSheet = true),
  };

  type CamDrag = { corner: [number, number] | null; x: number; y: number; start: CameraKey };
  let camDrag: CamDrag | null = null;
  const camKey = $derived(overlay ? keyAt(overlay.keyframes, camRecNs) : null);

  function camDown(e: PointerEvent, corner: [number, number] | null) {
    if (e.button !== 0 || !camKey || playing) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    camDrag = { corner, x: e.clientX, y: e.clientY, start: $state.snapshot(camKey) as CameraKey };
  }

  const camFrames = perFrame<CameraKey>((key) => {
    if (overlay) void edit({ op: 'set_camera_key', overlay_id: overlay.id, key }, 'cam-drag');
  });

  function camMove(e: PointerEvent) {
    if (!camDrag || !frame) return;
    const s = camDrag.start;
    const aspect = shapeAspect(s.shape);
    const css = frame.rect;
    const canvasPx = frame.canvas_px;
    const dx = e.clientX - camDrag.x;
    const dy = e.clientY - camDrag.y;
    if (camDrag.corner) {
      const [sx, sy] = camDrag.corner;
      const { w: w0, h: h0 } = shapeSize(Math.min(css.w, css.h) * s.size_norm, aspect);
      const size = Math.min(Math.max(s.size_norm * Math.max(1 + (dx * sx) / w0 + (dy * sy) / h0, 0.05), CAMERA_SIZE_MIN), CAMERA_SIZE_MAX);
      camFrames.push({ ...s, size_norm: size, center_norm: clampCenter(canvasPx, aspect, size, s.center_norm) });
      return;
    }
    const c = { x: s.center_norm.x + dx / css.w, y: s.center_norm.y + dy / css.h };
    camFrames.push({ ...s, center_norm: snapCenter(canvasPx, aspect, s.size_norm, c, (12 * canvasPx.w) / css.w) });
  }

  function camUp() {
    if (!camDrag) return;
    camDrag = null;
    camFrames.flush();
    void steps.seal();
  }

  function camWheel(e: WheelEvent) {
    if (!camKey || !overlay) return;
    e.preventDefault();
    void edit(
      { op: 'set_camera_key', overlay_id: overlay.id, key: { ...camKey, zoom: Math.min(Math.max(camKey.zoom * Math.exp(-e.deltaY / 400), 1), CAMERA_ZOOM_MAX) } },
      'cam-wheel',
    );
  }

  const camRect = $derived(frame?.camera && previewEl ? frame.camera : null);

  const blurs = $derived(doc?.redactions ?? []);
  const shownBlurs = $derived(blurs.filter((b) => b.start_rec_ns <= recNs && recNs < b.end_rec_ns));
  const blurSel = $derived(blurs.find((b) => b.id === selectedBlur) ?? null);

  const zooms = $derived(doc?.zooms ?? []);
  const zoomSel = $derived(zooms.find((z) => z.id === selectedZoom) ?? null);
  const drawings = $derived(doc?.annotations ?? []);
  const drawSel = $derived(drawings.find((a) => a.id === selectedDraw) ?? null);
  const shownDrawings = $derived(drawings.filter((a) => a.start_rec_ns <= recNs && recNs < a.end_rec_ns));
  const lanes = $derived<ItemLane[]>([
    { kind: 'draw', name: 'Draw', items: drawings.map((a) => ({ ...a, label: drawLabel(a.kind) })) },
    { kind: 'zoom', name: 'Zoom', items: zooms.map((z) => ({ ...z, label: zoomLabel(z) })) },
    { kind: 'blur', name: 'Blur', items: blurs.map((b) => ({ ...b, label: blurLabel(b.style) })) },
    {
      kind: 'voice',
      name: 'Voice',
      items: sounds.map((s) => ({
        id: s.id,
        label: voiceName(st?.tracks ?? [], s.track_id),
        start_tl_ns: s.start_tl_ns,
        end_tl_ns: s.start_tl_ns + soundLen(s),
        src_in_ns: s.src_in_ns,
        peaks: takePeaks[s.track_id] ?? null,
      })),
    },
  ]);

  async function soundFix(evenLoudness: boolean, lessNoise: boolean) {
    const u = await run(editor.soundFix(evenLoudness, lessNoise));
    if (u) absorb(u);
  }

  function deleteVoice() {
    if (!selectedVoice) return;
    void edit({ op: 'delete_sounds', ids: [selectedVoice] });
    selectedItem = null;
  }

  function moveItem(kind: string, id: string, s: number, e: number) {
    if (kind === 'voice') {
      const it = sounds.find((x) => x.id === id);
      const file = st?.tracks.find((t) => t.id === it?.track_id)?.duration_ns;
      if (it) void edit({ op: 'upsert_sound', item: dragSound($state.snapshot(it) as Sound, file ?? it.src_out_ns, s, e) });
      return;
    }
    const span = recSpan(clips, s, e);
    if (!span) return;
    const at = { start_rec_ns: span[0], end_rec_ns: span[1] };
    const b = blurs.find((x) => x.id === id);
    const z = zooms.find((x) => x.id === id);
    const a = drawings.find((x) => x.id === id);
    if (kind === 'draw' && a) void edit({ op: 'upsert_annotation', item: { ...a, ...at } });
    if (kind === 'blur' && b) void edit({ op: 'upsert_redaction', item: { ...b, ...at } });
    if (kind === 'zoom' && z) void edit({ op: 'upsert_zoom', item: { ...z, ...at, auto: false } });
  }

  function selectItem(kind: ItemKind, id: string | null) {
    if (id === null) {
      selectedItem = null;
      return;
    }
    selectedItem = { kind, id };
    tab = kind === 'voice' ? 'audio' : kind;
    selectedText = null;
    editingText = null;
    selected = [];
    const b = [...blurs, ...zooms, ...drawings].find((x) => x.id === id);
    const first = b ? onTimeline(clips, b)[0] : undefined;
    if (b && first && (recNs < b.start_rec_ns || recNs >= b.end_rec_ns)) seek(first[0] + Math.min(500_000_000, (first[1] - first[0]) / 2), true);
  }

  function addBlur(rect?: Redaction['rect_norm']) {
    if (!doc) return;
    if (playing) void editor.pause();
    const at = locate(clips, st0, Math.min(Math.max(0, playhead), duration - 1));
    if (!at) return;
    const b = newRedaction(crypto.randomUUID(), at.rec_ns, spanClip(clips, at.index, at.rec_ns).src_out_rec_ns, rect);
    void edit({ op: 'upsert_redaction', item: b });
    selectItem('blur', b.id);
  }

  function addZoom() {
    if (!doc) return;
    if (playing) void editor.pause();
    const at = locate(clips, st0, Math.min(Math.max(0, playhead), duration - 1));
    if (!at) return;
    const here = zoomAt(zooms, at.rec_ns);
    if (here) {
      selectItem('zoom', here.id);
      return;
    }
    const z = newZoom(crypto.randomUUID(), at.rec_ns, spanClip(clips, at.index, at.rec_ns), zooms);
    if (!z) {
      error = 'There is no room for a zoom here.';
      return;
    }
    void edit({ op: 'upsert_zoom', item: z });
    selectItem('zoom', z.id);
  }

  async function zoomToClicks() {
    selectedItem = null;
    const u = await run(steps.track(editor.zoomToClicks()));
    if (u) absorb(u);
  }

  function changeZoom(z: Zoom, coalesce?: string) {
    void edit({ op: 'upsert_zoom', item: { ...z, auto: false } }, coalesce && `${coalesce}-${z.id}`);
  }

  function deleteZoom() {
    if (!selectedZoom) return;
    void edit({ op: 'delete_zooms', ids: [selectedZoom] });
    selectedItem = null;
  }

  const zoomThumb = $derived.by(() => {
    if (!thumbs) return null;
    const i = Math.floor(recNs / 1e6 / thumbs.step_ms);
    return thumbs.ready.has(i) ? `${scUrl('thumb')}/${thumbs.step_ms}/${i}.png` : null;
  });

  let panDrag: { x: number; y: number; start: Zoom } | null = null;
  const panFrames = perFrame<Zoom>((z) => changeZoom(z, 'zoom-pan'));

  function panDown(e: PointerEvent) {
    if (e.button !== 0 || !zoomSel) return;
    const p = previewPoint(e);
    if (p && frame?.text?.some((t) => inBox(boxOf(t.quad), p.x, p.y))) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    panDrag = { x: e.clientX, y: e.clientY, start: $state.snapshot(zoomSel) as Zoom };
  }

  function panMove(e: PointerEvent) {
    const sc = frame?.screen;
    if (!panDrag || !sc || sc.w <= 0 || sc.h <= 0) return;
    panFrames.push(panZoom(panDrag.start, (e.clientX - panDrag.x) / sc.w, (e.clientY - panDrag.y) / sc.h));
  }

  function panUp() {
    if (!panDrag) return;
    panDrag = null;
    panFrames.flush();
    void steps.seal();
  }

  let drawing = $state<DrawKind | null>(null);
  let lastShape: DrawKind = 'arrow';
  const drawStyle: Record<DrawKind, { color: Rgba; width_1080: number }> = {
    arrow: { color: hexToRgba('#ff3b30'), width_1080: DRAW_WIDTH },
    box: { color: hexToRgba('#ff3b30'), width_1080: DRAW_WIDTH },
    highlight: { color: hexToRgba('#ffd60a'), width_1080: DRAW_WIDTH },
  };

  function armShape(kind: DrawKind | null) {
    drawing = kind;
    if (!kind) return;
    lastShape = kind;
    armDraw(false);
    selectedItem = null;
    tab = 'draw';
    if (playing) void editor.pause();
  }

  function addDrawing(kind: DrawKind, from: PointF, to: PointF) {
    const shape = drawnShape(kind, from, to);
    const at = locate(clips, st0, Math.min(Math.max(0, playhead), duration - 1));
    if (!shape || !at) return;
    drawing = null;
    const id = crypto.randomUUID();
    const item = { id, ...newSpan(at.rec_ns, spanClip(clips, at.index, at.rec_ns).src_out_rec_ns), kind, ...shape, ...$state.snapshot(drawStyle[kind]) };
    void edit({ op: 'upsert_annotation', item });
    selectItem('draw', id);
  }

  function changeDrawing(item: Annotation, coalesce?: string) {
    if (item.kind in drawStyle) drawStyle[item.kind as DrawKind] = { color: item.color, width_1080: item.width_1080 };
    void edit({ op: 'upsert_annotation', item }, coalesce && `${coalesce}-${item.id}`);
  }

  function deleteDraw() {
    if (!selectedDraw) return;
    void edit({ op: 'delete_annotations', ids: [selectedDraw] });
    selectedItem = null;
  }

  function armDraw(on: boolean) {
    if (on) drawing = null;
    drawingBlur = on;
    drawDrag = null;
    if (on && playing) void editor.pause();
  }

  function drawDown(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    const r = (e.currentTarget as Element).getBoundingClientRect();
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;
    drawDrag = { x0: x, y0: y, x1: x, y1: y };
  }

  function drawMove(e: PointerEvent) {
    if (!drawDrag) return;
    const r = (e.currentTarget as Element).getBoundingClientRect();
    drawDrag = { ...drawDrag, x1: e.clientX - r.left, y1: e.clientY - r.top };
  }

  function drawUp(e: PointerEvent) {
    const d = drawDrag;
    drawDrag = null;
    if (!d) return;
    const r = (e.currentTarget as Element).getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return;
    const rect = drawnRect({ x: d.x0 / r.width, y: d.y0 / r.height }, { x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height });
    if (!rect) return;
    drawingBlur = false;
    addBlur(rect);
  }

  function deleteBlur() {
    if (!selectedBlur) return;
    void edit({ op: 'delete_redactions', ids: [selectedBlur] });
    selectedItem = null;
  }

  type BlurDrag = { id: string; corner: [number, number] | null; x: number; y: number; start: Redaction };
  let blurDrag: BlurDrag | null = null;

  function blurDown(e: PointerEvent, b: Redaction, corner: [number, number] | null) {
    if (e.button !== 0 || playing) return;
    const p = previewPoint(e);
    if (!corner && p && frame?.text?.some((t) => inBox(boxOf(t.quad), p.x, p.y))) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    if (selectedBlur !== b.id) selectItem('blur', b.id);
    blurDrag = { id: b.id, corner, x: e.clientX, y: e.clientY, start: $state.snapshot(b) as Redaction };
  }

  const blurFrames = perFrame<Redaction>((item) => void edit({ op: 'upsert_redaction', item }, `blur-${item.id}`));
  function blurMove(e: PointerEvent) {
    const sc = frame?.screen;
    if (!blurDrag || !sc || sc.w <= 0 || sc.h <= 0) return;
    const s = blurDrag.start;
    const rect = dragRect(s.rect_norm, (e.clientX - blurDrag.x) / sc.w, (e.clientY - blurDrag.y) / sc.h, blurDrag.corner);
    blurFrames.push({ ...s, rect_norm: rect });
  }

  function blurUp() {
    if (!blurDrag) return;
    blurDrag = null;
    blurFrames.flush();
    void steps.seal();
  }

  function focusOnMount(node: HTMLTextAreaElement) {
    node.focus();
    node.select();
  }
</script>

<svelte:window
  {onkeydown}
  onpointermove={(e) => {
    camMove(e);
    onTextMove(e);
    blurMove(e);
    panMove(e);
  }}
  onpointerup={() => {
    camUp();
    onTextUp();
    blurUp();
    panUp();
  }}
/>

{#if exportSheet}
  <ExportSheet
    frame={doc?.output.canvas.aspect ?? 'original'}
    onframe={(shape) => edit({ op: 'set_canvas', canvas: { ...doc!.output.canvas, aspect: shape } })}
    range={exportRange}
    onclose={() => (exportSheet = false)}
    onstarted={(job) => {
      exportProgress = null;
      toast = null;
      exportJob = job;
      exportState = { id: job, state: 'preparing' };
    }}
  />
{/if}

<div class="editor">
  <header class="toolbar" data-tauri-drag-region>
    <div class="title" data-tauri-drag-region>
      {#if titleDraft !== null}
        <input
          class="name-input"
          aria-label="Name"
          maxlength="100"
          bind:value={titleDraft}
          use:focusSelect
          onkeydown={(e) => {
            if (e.key === 'Enter') commitTitle();
            if (e.key === 'Escape') titleDraft = null;
          }}
          onblur={commitTitle}
        />
      {:else}
        <button class="plain name" title="Rename" disabled={!st} onclick={() => (titleDraft = st?.title ?? '')}>{st?.title ?? 'Editor'}</button>
      {/if}
      <span class="muted tnum small">{formatTime(duration)}</span>
    </div>
    <div class="transport">
      <button class="plain icon" title="Go to start (Home)" onclick={() => seek(0, true)} aria-label="Go to start"><Icon name="start" size={15} /></button>
      <button class="play" onclick={togglePlay} aria-label={playing ? 'Pause' : 'Play'} title="Play/Pause (Space)">
        <Icon name={playing ? 'pause' : 'play'} size={16} />
      </button>
      <span class="time tnum">{formatTime(playhead)} <span class="muted">/ {formatTime(duration)}</span></span>
      {#if shuttleRate !== 0}<span class="shuttle tnum" aria-live="polite">{shuttleRate < 0 ? '◀◀' : '▶▶'} {Math.abs(shuttleRate)}×</span>{/if}
    </div>
    <div class="right">
      <button class="plain icon tool" disabled={!canUndo} onclick={undo} title={`Undo (${kbd('⌘Z')})`} aria-label="Undo"><Icon name="undo" size={15} /></button>
      <button class="plain icon tool" disabled={!canRedo} onclick={redo} title={`Redo (${kbd('⇧⌘Z')})`} aria-label="Redo"><Icon name="redo" size={15} /></button>
      <button class="plain icon tool" disabled={!doc || takeBusy} onclick={() => openPanel(panel === 'versions' ? null : 'versions')} aria-expanded={panel === 'versions'} title="Earlier versions of this project" aria-label="Earlier versions"><Icon name="clock" size={15} /></button>
      <button class="plain icon tool" disabled={!doc} onclick={() => void saveFrame()} title="Save this frame as a picture (F)" aria-label="Save this frame as a picture"><Icon name="picture" size={15} /></button>
      {#if exporting}
        <div class="progress" title="Exporting {pct}%">
          <span class="bar"><span style:width="{pct}%"></span></span>
          <span class="tnum small">{pct}%</span>
          <button class="plain small" onclick={() => exportJob && api.cancelExport(exportJob)}>Cancel</button>
        </div>
      {:else}
        <button class="primary" onclick={() => (exportSheet = true)} disabled={!doc} title={`Export (${kbd('⌘E')})`}>
          <Icon name="export" size={14} /> Export…
        </button>
      {/if}
    </div>
  </header>

  <main class="middle">
    <div class="stagewrap">
      <div class="preview" bind:this={previewEl} class:native={frame?.native ?? true} role="presentation" onpointerdown={onPreviewDown}>
        {#if frame && !frame.native}
          <canvas
            bind:this={liveCanvas}
            class="live"
            style:left="{frame.rect.x - (previewEl?.getBoundingClientRect().left ?? 0)}px"
            style:top="{frame.rect.y - (previewEl?.getBoundingClientRect().top ?? 0)}px"
            style:width="{frame.rect.w}px"
            style:height="{frame.rect.h}px"
          ></canvas>
        {:else}
          <canvas bind:this={liveCanvas} class="live hidden"></canvas>
        {/if}
        {#if frame && previewEl && guides.x !== null}
          {@const o = previewEl.getBoundingClientRect()}
          <span class="guide v" style:left="{frame.rect.x - o.left + guides.x * frame.rect.w}px" style:top="{frame.rect.y - o.top}px" style:height="{frame.rect.h}px"></span>
        {/if}
        {#if frame && previewEl && guides.y !== null}
          {@const o = previewEl.getBoundingClientRect()}
          <span class="guide h" style:top="{frame.rect.y - o.top + guides.y * frame.rect.h}px" style:left="{frame.rect.x - o.left}px" style:width="{frame.rect.w}px"></span>
        {/if}
        {#if zoomSel && zoomSel.start_rec_ns <= recNs && recNs < zoomSel.end_rec_ns && frame?.screen && !playing && previewEl}
          {@const o = previewEl.getBoundingClientRect()}
          <div
            class="pan"
            style:left="{frame.rect.x - o.left}px"
            style:top="{frame.rect.y - o.top}px"
            style:width="{frame.rect.w}px"
            style:height="{frame.rect.h}px"
            role="presentation"
            title="Drag the picture to choose what the zoom shows"
            onpointerdown={panDown}
          ></div>
        {/if}
        {#if textQuad && textSel && !playing && previewEl && frame}
          {@const o = previewEl.getBoundingClientRect()}
          {@const bx = boxOf(textQuad.quad)}
          <div
            class="tbox"
            style:left="{frame.rect.x - o.left + bx.cx}px"
            style:top="{frame.rect.y - o.top + bx.cy}px"
            style:width="{bx.w + 12}px"
            style:height="{bx.h + 12}px"
            style:transform="translate(-50%, -50%) rotate({bx.angle}rad)"
            role="presentation"
            onpointerdown={(e) => startTextDrag(e, 'move')}
            ondblclick={() => (editingText = textSel.id)}
          >
            {#if editingText === textSel.id}
              {@const short = Math.min(frame.rect.w, frame.rect.h)}
              <textarea
                class="inline"
                value={textSel.content}
                style:font-family="'{textSel.style.font_family}', system-ui"
                style:font-weight={textSel.style.weight}
                style:font-style={textSel.style.italic ? 'italic' : 'normal'}
                style:font-size="{(textSel.style.size_1080 * short) / 1080 * textSel.transform.scale}px"
                style:line-height={textSel.style.line_height}
                style:text-align={textSel.style.align}
                style:text-transform={textSel.style.uppercase ? 'uppercase' : 'none'}
                oninput={(e) => textChange({ ...textSel, content: e.currentTarget.value }, `text-${textSel.id}`)}
                onkeydown={(e) => {
                  if (e.key === 'Escape' || (e.key === 'Enter' && (e.metaKey || e.ctrlKey))) {
                    e.preventDefault();
                    editingText = null;
                  }
                  e.stopPropagation();
                }}
                onblur={() => (editingText = null)}
                onpointerdown={(e) => e.stopPropagation()}
                use:focusOnMount
              ></textarea>
            {:else}
              {#each [[-1, -1], [1, -1], [-1, 1], [1, 1]] as c (c.join())}
                <span
                  class="handle"
                  style:left={c[0] < 0 ? '0' : '100%'}
                  style:top={c[1] < 0 ? '0' : '100%'}
                  role="presentation"
                  onpointerdown={(e) => startTextDrag(e, 'scale')}
                ></span>
              {/each}
              <span class="rot" role="presentation" title="Rotate" onpointerdown={(e) => startTextDrag(e, 'rotate')}></span>
            {/if}
          </div>
        {/if}
        {#if frame?.screen && !playing && previewEl}
          {@const origin = previewEl.getBoundingClientRect()}
          {@const sc = frame.screen}
          {#each looked?.places ?? [] as p (p.start_rec_ns)}
            <div
              class="looked"
              style:left="{frame.rect.x - origin.left + sc.x + p.rect_norm.x * sc.w}px"
              style:top="{frame.rect.y - origin.top + sc.y + p.rect_norm.y * sc.h}px"
              style:width="{p.rect_norm.w * sc.w}px"
              style:height="{p.rect_norm.h * sc.h}px"
            ></div>
          {/each}
          {#each shownBlurs as b (b.id)}
            {@const on = b.id === selectedBlur}
            <div
              class="blurbox"
              class:sel={on}
              style:left="{frame.rect.x - origin.left + sc.x + b.rect_norm.x * sc.w}px"
              style:top="{frame.rect.y - origin.top + sc.y + b.rect_norm.y * sc.h}px"
              style:width="{b.rect_norm.w * sc.w}px"
              style:height="{b.rect_norm.h * sc.h}px"
              role="presentation"
              onpointerdown={(e) => blurDown(e, b, null)}
            >
              {#if on}
                {#each [[-1, -1], [1, -1], [-1, 1], [1, 1]] as c (c.join())}
                  <span
                    class="handle"
                    style:left={c[0] < 0 ? '0' : '100%'}
                    style:top={c[1] < 0 ? '0' : '100%'}
                    role="presentation"
                    onpointerdown={(e) => blurDown(e, b, [c[0], c[1]])}
                  ></span>
                {/each}
                <div class="blurbar" role="toolbar" aria-label="Blur box" tabindex="-1" onpointerdown={(e) => e.stopPropagation()}>
                  <div class="segmented" role="radiogroup" aria-label="Look">
                    <button role="radio" aria-checked={b.style === 'pixelate'} onclick={() => void edit({ op: 'upsert_redaction', item: { ...b, style: 'pixelate' } })}>Blur</button>
                    <button role="radio" aria-checked={b.style === 'black'} onclick={() => void edit({ op: 'upsert_redaction', item: { ...b, style: 'black' } })}>Black</button>
                  </div>
                  <button class="plain icon" title="Delete (⌫)" aria-label="Delete blur box" onclick={deleteBlur}><Icon name="trash" size={13} /></button>
                </div>
              {/if}
            </div>
          {/each}
        {/if}
        {#if frame?.screen && !playing && previewEl && (drawing || shownDrawings.length)}
          {@const origin = previewEl.getBoundingClientRect()}
          <div class="drawings" style:left="{frame.rect.x - origin.left + frame.screen.x}px" style:top="{frame.rect.y - origin.top + frame.screen.y}px">
            <DrawOverlay
              items={shownDrawings}
              selected={selectedDraw}
              {drawing}
              w={frame.screen.w}
              h={frame.screen.h}
              onselect={(id) => selectItem('draw', id)}
              onchange={changeDrawing}
              onseal={() => void steps.seal()}
              ondrawn={addDrawing}
            />
          </div>
        {/if}
        {#if drawingBlur && frame?.screen && !playing && previewEl}
          {@const origin = previewEl.getBoundingClientRect()}
          {@const sc = frame.screen}
          <div
            class="drawarea"
            style:left="{frame.rect.x - origin.left + sc.x}px"
            style:top="{frame.rect.y - origin.top + sc.y}px"
            style:width="{sc.w}px"
            style:height="{sc.h}px"
            role="application"
            aria-label="Drawing area: drag across what to hide"
            onpointerdown={drawDown}
            onpointermove={drawMove}
            onpointerup={drawUp}
            onpointercancel={() => (drawDrag = null)}
          >
            {#if drawDrag}
              <span
                class="drawn"
                style:left="{Math.min(drawDrag.x0, drawDrag.x1)}px"
                style:top="{Math.min(drawDrag.y0, drawDrag.y1)}px"
                style:width="{Math.abs(drawDrag.x1 - drawDrag.x0)}px"
                style:height="{Math.abs(drawDrag.y1 - drawDrag.y0)}px"
              ></span>
            {/if}
          </div>
        {/if}
        {#if camRect && frame?.phone && previewEl}
          {@const origin = previewEl.getBoundingClientRect()}
          <div
            class="stand-in"
            style:left="{frame.rect.x - origin.left + camRect.x}px"
            style:top="{frame.rect.y - origin.top + camRect.y}px"
            style:width="{camRect.w}px"
            style:height="{camRect.h}px"
          >
            <PhoneBubbleLabel phone={frame.phone} />
          </div>
        {/if}
        {#if camRect && camKey?.visible && !playing && previewEl}
          {@const origin = previewEl.getBoundingClientRect()}
          <div
            class="cam"
            class:round={camKey.shape === 'circle'}
            style:left="{frame!.rect.x - origin.left + camRect.x}px"
            style:top="{frame!.rect.y - origin.top + camRect.y}px"
            style:width="{camRect.w}px"
            style:height="{camRect.h}px"
            role="presentation"
            onpointerdown={(e) => camDown(e, null)}
            onwheel={camWheel}
          >
            {#each [[-1, -1], [1, -1], [-1, 1], [1, 1]] as c (c.join())}
              <span
                class="handle"
                style:left={c[0] < 0 ? '0' : '100%'}
                style:top={c[1] < 0 ? '0' : '100%'}
                role="presentation"
                onpointerdown={(e) => camDown(e, [c[0], c[1]])}
              ></span>
            {/each}
          </div>
        {/if}
      </div>
    </div>
    <aside class="side">
      {#if doc && st}
        <Inspector
          {doc}
          tracks={st.tracks}
          {selected}
          recNs={camRecNs}
          cameraOverlay={overlay}
          segmentId={frame?.segment ?? null}
          segmentCount={st.segments.length}
          canvasPx={frame?.canvas_px ?? { w: 1920, h: 1080 }}
          bind:tab
          text={textSel}
          {fonts}
          system={systemFonts}
          unresolved={textQuad?.unresolved ?? 0}
          onaddtext={addText}
          onaddkeys={addKeys}
          onselecttext={selectText}
          ontext={textChange}
          ontextduplicate={duplicateText}
          ontextorder={orderText}
          ontextdelete={deleteText}
          onpick={pickColor}
          onseal={() => void steps.seal()}
          {clips}
          blur={blurSel}
          {drawingBlur}
          canDrawBlur={!!frame?.screen}
          onaddblur={() => addBlur()}
          onfindtext={st?.finds_text ? () => openPanel('sensitive') : undefined}
          ondrawblur={armDraw}
          onselectblur={(id) => selectItem('blur', id)}
          onblurstyle={(b, style) => void edit({ op: 'upsert_redaction', item: { ...b, style } })}
          ondeleteblur={deleteBlur}
          zoom={zoomSel}
          hasClicks={st.has_clicks ?? false}
          knowsClicks={st.knows_clicks ?? true}
          pointerApart={st.pointer_apart ?? false}
          aspect={frame?.screen && frame.screen.h > 0 ? frame.screen.w / frame.screen.h : 16 / 9}
          thumb={zoomThumb}
          onaddzoom={addZoom}
          onzoomclicks={() => void zoomToClicks()}
          onselectzoom={(id) => selectItem('zoom', id)}
          onzoom={changeZoom}
          ondeletezoom={deleteZoom}
          annotation={drawSel}
          voice={sounds.find((s) => s.id === selectedVoice) ?? null}
          ondeletevoice={deleteVoice}
          onfix={soundFix}
          {drawing}
          ondraw={armShape}
          onselectdraw={(id) => selectItem('draw', id)}
          onannotation={changeDrawing}
          ondeletedraw={deleteDraw}
          onedit={(op, c) => void edit(op, c)}
          onsplit={split}
          onduplicate={duplicate}
          ondelete={deleteSelection}
        />
      {/if}
    </aside>
  </main>

  <section class="bottom">
    {#if panel === 'camera' || panel === 'voice'}
      <CameraTakePanel
        voice={panel === 'voice'}
        {playhead}
        onbusy={(b) => (takeBusy = b)}
        onadded={() => void load()}
        onkept={() => void load()}
        onclose={() => (panel = null)}
      />
    {/if}
    {#if panel === 'silences'}
      <SilencePanel
        {revision}
        onpreview={(r) => (silenceMarks = r)}
        onremove={async (ranges) => {
          const u = await editor.edit({ op: 'delete_ranges', ranges });
          absorb(u);
          range = null;
        }}
        onclose={() => openPanel(null)}
      />
    {/if}
    {#if panel === 'sensitive'}
      <SensitivePanel
        {clips}
        onlook={(s, tl) => {
          looked = s;
          seek(tl, true);
        }}
        onadd={async (items) => {
          await edit({ op: 'add_redactions', items });
          return !error;
        }}
        onclose={() => openPanel(null)}
      />
    {/if}
    {#if panel === 'versions'}
      <VersionsPanel onrestore={(u) => absorb(u)} onclose={() => openPanel(null)} />
    {/if}
    {#if panel === 'markers'}
      <MarkersPanel
        {markers}
        {chapters}
        focus={newMarker}
        onadd={() => void addMarker()}
        onrename={renameMarker}
        ondelete={(id) => void edit({ op: 'delete_markers', ids: [id] })}
        onseek={(tl) => seek(tl, true)}
        onclose={() => openPanel(null)}
      />
    {/if}
    {#if panel === 'captions'}
      <CaptionsPanel {revision} onupdate={absorb} onclose={() => openPanel(null)} />
    {/if}
    <div class="tlbar">
      <button class="plain" onclick={split} title="Split at playhead (S)"><Icon name="scissors" size={14} /> Split</button>
      <button class="plain" onclick={() => void hold()} disabled={!doc} title="Keep the picture still at the playhead (H)"><Icon name="pause" size={14} /> Hold</button>
      <button class="plain" onclick={() => void deleteSelection()} disabled={!selected.length && !range} title="Delete selection (⌫)"><Icon name="trash" size={14} /> Delete</button>
      <button class="plain" onclick={() => void copy(true)} disabled={!selected.length && !range} title={`Cut (${kbd('⌘X')})`}>Cut</button>
      <button class="plain" onclick={() => void copy(false)} disabled={!selected.length && !range} title={`Copy (${kbd('⌘C')})`}>Copy</button>
      <button class="plain" onclick={paste} disabled={clipboardNs <= 0} title={`Paste at playhead (${kbd('⌘V')})`}>Paste</button>
      <button class="plain" onclick={addText} title="Add text at the playhead (T)"><Icon name="text" size={14} /> Text</button>
      <button class="plain" aria-pressed={drawing !== null} class:on={drawing !== null} onclick={() => armShape(drawing ? null : lastShape)} disabled={!doc} title="Draw an arrow, a box or a highlight on the screen (D)"><Icon name="arrow" size={14} /> Draw</button>
      <button class="plain" onclick={() => addBlur()} disabled={!doc} title="Hide part of the screen from the playhead (B)"><Icon name="blur" size={14} /> Blur</button>
      <button class="plain" onclick={addZoom} disabled={!doc} title="Zoom in on the screen from the playhead (Z)"><Icon name="zoom" size={14} /> Zoom</button>
      <button class="plain" onclick={() => openPanel(panel === 'silences' ? null : 'silences')} aria-expanded={panel === 'silences'} disabled={!doc || takeBusy} title="Find the pauses and cut them out">Remove Silences…</button>
      <button class="plain" onclick={() => openPanel(panel === 'markers' ? null : 'markers')} aria-expanded={panel === 'markers'} disabled={!doc || takeBusy} title="Name the markers and copy them as chapters (M adds one)">Markers…</button>
      {#if mac}<button class="plain" onclick={() => openPanel(panel === 'captions' ? null : 'captions')} aria-expanded={panel === 'captions'} disabled={!doc || takeBusy} title="Turn the speech into captions on this Mac">{CAPTIONS_BUTTON}</button>{/if}
      <button
        class="plain"
        onclick={() => openPanel(panel === 'camera' ? null : 'camera')}
        aria-expanded={panel === 'camera'}
        disabled={!doc || takeBusy}
        title="Record yourself with the camera from the playhead while the video plays"><Icon name="camera" size={14} /> Record Camera…</button>
      <button
        class="plain"
        onclick={() => openPanel(panel === 'voice' ? null : 'voice')}
        aria-expanded={panel === 'voice'}
        disabled={!doc || takeBusy}
        title="Record a voice-over from the playhead while the video plays"><Icon name="mic" size={14} /> Record Voice…</button>
      <span class="spacer"></span>
      {#if range}<span class="badge">Range {formatTime(Math.abs(range[1] - range[0]))}</span>{/if}
      {#if selected.length}<span class="badge">{selected.length} selected</span>{/if}
      <span class="spacer"></span>
      <span class="caption muted hint">Shift-drag to select a range · I/O set it</span>
      <span class="zoomers">
      <button class="plain icon" onclick={() => (pxPerSec = Math.max(pxPerSec / 1.4, 2))} aria-label="Zoom out" title="Zoom the timeline out">−</button>
      <input type="range" class="zoom" min="0" max="1" step="0.001" aria-label="Timeline zoom"
        value={Math.log(pxPerSec / 2) / Math.log(300)}
        oninput={(e) => (pxPerSec = 2 * Math.pow(300, Number(e.currentTarget.value)))} />
      <button class="plain icon" onclick={() => (pxPerSec = Math.min(pxPerSec * 1.4, 600))} aria-label="Zoom in" title="Zoom the timeline in">+</button>
      <button class="plain" onclick={fitZoom} title="Fit the whole timeline in view">Fit</button>
      <button class="plain" aria-pressed={snapping} class:on={snapping} onclick={toggleSnapping} title="Snap to the playhead, cuts and text edges (N)">Snap</button>
      </span>
    </div>
    <div class="timeline" style:height="{timelineH}px" bind:this={timelineEl}>
      {#if doc}
        <Timeline
          bind:height={timelineH}
          {clips}
          text={doc.text}
          keys={overlay?.keyframes ?? []}
          keysSource={overlay && takes.includes(overlay.track_id) ? overlay.track_id : null}
          {takes}
          {takeThumbs}
          {takePeaks}
          {playhead}
          {selected}
          {range}
          {markers}
          marks={panel === 'silences' ? silenceMarks : []}
          {lanes}
          selectedItem={selectedItem?.id ?? null}
          onselectitem={(kind, id) => selectItem(kind as ItemKind, id)}
          onitemmove={moveItem}
          {thumbs}
          {cameraThumbs}
          {snapping}
          peaks={hasCamera ? systemPeaks : peaks}
          cameraClips={hasCamera ? camClips : null}
          cameraPeaks={micPeaks}
          {linked}
          onlink={(l) => void setLinked(l)}
          onslide={(id, by) => void edit({ op: 'slide_clip', id, by_tl_ns: by })}
          bind:pxPerSec
          onseek={seek}
          onselect={(ids) => {
            selected = ids;
            if (ids.length) selectedItem = null;
            if (ids.length) tab = 'clip';
          }}
          onrange={(r) => (range = r)}
          onholdlength={(id, len) => void edit({ op: 'set_hold_length', id, len_ns: len })}
          ontrim={(id, edge, rec) => void edit({ op: 'trim', clip_id: id, edge, rec_ns: rec })}
          onmove={(id, to) => void edit({ op: 'move_clip', id, to_index: to })}
          {selectedText}
          onselecttext={selectText}
          ontextmove={(id, s, e) => {
            const it = textItems.find((t) => t.id === id);
            if (it) textChange({ ...($state.snapshot(it) as TextItemFull), start_tl_ns: s, end_tl_ns: e });
          }}
        />
      {/if}
    </div>
    {#if autoCaptions}
      <div class="status" role="status"><span>{autoCaptions}</span></div>
    {/if}
    {#if st?.newer}
      <div class="status" role="status"><Icon name="warning" size={13} /><span>{st.newer}</span></div>
    {/if}
    {#if st?.offer}
      <div class="status" role="status">
        <span>{st.offer}</span>
        <button class="link" title="Adds the other copy to your Library and opens it. This one stays." onclick={() => void answerOffer(true)}>Copy It Here</button>
        <button class="link" onclick={() => void answerOffer(false)}>Dismiss</button>
      </div>
    {/if}
    {#if captureBanner}
      <div class="status" role="status">
        <span>{captureBanner.text}{captureBanner.reload ? ' —' : ''}</span>
        {#if captureBanner.reload}<button class="link" disabled={reloading} onclick={reloadCapture}>Reload</button>{/if}
      </div>
    {/if}
    {#if st?.kept_take && !takeBusy}
      <KeptTake take={st.kept_take} onchange={() => void load()} />
    {/if}
    {#if error || toast}
      <div class="status" role="status">
        {#if error}<span class="err"><Icon name="warning" size={13} /> {error}</span>{/if}
        {#if toast && !error}
          {#if toast.startsWith('/') || /^[A-Z]:\\/.test(toast)}
            <span>Exported {toast.split('/').pop()}.</span>
            <button class="link" onclick={() => api.reveal(toast!)}>{revealLabel()}</button>
            {#if hostOs() === 'macos'}<button class="link" onclick={(e) => appApi.shareFile(toast!, 'editor', shareAt(e)).catch((x) => (error = errorText(x)))}>{SHARE}</button>{/if}
            <button class="link" onclick={() => editor.copyFile(toast!)}>Copy</button>
            <button class="link" onclick={() => editor.openFile(toast!)}>Open</button>
          {:else}
            <span>{toast}</span>
          {/if}
        {/if}
        <button class="plain icon" aria-label="Dismiss" onclick={() => ((error = null), (toast = null))}><Icon name="close" size={12} /></button>
      </div>
    {/if}
  </section>
</div>

<style>
  .editor {
    position: fixed;
    inset: 0;
    display: grid;
    grid-template-rows: 52px minmax(0, 1fr) auto;
    grid-template-columns: minmax(0, 1fr);
    background: transparent;
  }
  .toolbar {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: 12px;
    padding: 0 12px 0 84px;
    background: var(--window);
    border-bottom: 1px solid var(--separator);
  }
  .title {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
    max-width: 320px;
    padding: 1px 4px;
    font-size: inherit;
    justify-content: flex-start;
  }
  .name-input {
    font-weight: 600;
    width: 260px;
    min-height: 20px;
    padding: 0 4px;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .play {
    width: 34px;
    height: 34px;
    min-height: 34px;
    padding: 0;
    border-radius: 50%;
  }
  .tool {
    width: 30px;
    height: 26px;
  }
  .time {
    font-size: 13px;
    min-width: 130px;
  }
  .right {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 6px;
  }
  .progress {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .bar {
    width: 110px;
    height: 6px;
    border-radius: 3px;
    background: var(--fill-2);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .middle {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 340px;
    min-height: 0;
    min-width: 0;
  }
  .stagewrap {
    position: relative;
    padding: 0;
    min-width: 0;
    min-height: 0;
  }
  .preview {
    position: absolute;
    inset: 0;
    overflow: clip;
    background: #000;
  }
  .preview.native {
    background: transparent;
  }
  .live {
    position: absolute;
  }
  .live.hidden {
    visibility: hidden;
    width: 1px;
    height: 1px;
  }
  .pan {
    position: absolute;
    cursor: grab;
    touch-action: none;
  }
  .pan:active {
    cursor: grabbing;
  }
  .drawings {
    position: absolute;
  }
  .drawarea {
    position: absolute;
    cursor: crosshair;
    background: rgba(0, 0, 0, 0.15);
    touch-action: none;
  }
  .drawn {
    position: absolute;
    border: 2px dashed var(--accent);
    background: color-mix(in srgb, var(--accent) 15%, transparent);
    pointer-events: none;
  }
  .looked {
    position: absolute;
    border: 2px solid var(--orange);
    border-radius: 3px;
    pointer-events: none;
  }
  .blurbox {
    position: absolute;
    cursor: grab;
    outline: 1px dashed rgba(255, 255, 255, 0.75);
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  }
  .blurbox.sel {
    outline: 2px solid var(--accent);
  }
  .blurbar {
    position: absolute;
    left: 50%;
    bottom: calc(100% + 8px);
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
    border-radius: 8px;
    background: var(--window);
    box-shadow: var(--shadow-pop);
    cursor: default;
    white-space: nowrap;
  }
  .cam {
    position: absolute;
    cursor: grab;
    outline: 1px dashed rgba(255, 255, 255, 0.7);
  }
  .cam.round {
    border-radius: 50%;
  }
  .stand-in {
    position: absolute;
    pointer-events: none;
  }
  .handle {
    position: absolute;
    width: 10px;
    height: 10px;
    margin: -5px 0 0 -5px;
    border-radius: 50%;
    background: #fff;
    border: 1px solid rgba(0, 0, 0, 0.4);
    cursor: nwse-resize;
  }
  .tbox {
    position: absolute;
    outline: 1.5px solid var(--yellow);
    cursor: move;
  }
  .rot {
    position: absolute;
    left: 50%;
    top: -26px;
    width: 12px;
    height: 12px;
    margin-left: -6px;
    border-radius: 50%;
    background: var(--yellow);
    cursor: grab;
  }
  .rot::after {
    content: '';
    position: absolute;
    left: 5px;
    top: 12px;
    width: 1.5px;
    height: 14px;
    background: var(--yellow);
  }
  .inline {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    padding: 0;
    border: none;
    resize: none;
    overflow: hidden;
    background: transparent;
    color: transparent;
    caret-color: #fff;
    outline: none;
    -webkit-user-select: text;
    user-select: text;
  }
  .guide {
    position: absolute;
    background: #ff2d92;
    pointer-events: none;
  }
  .guide.v {
    width: 1px;
  }
  .guide.h {
    height: 1px;
  }
  .side {
    background: var(--window);
    border-left: 1px solid var(--separator);
    min-height: 0;
  }
  .bottom {
    position: relative;
    min-width: 0;
    background: var(--window);
    border-top: 1px solid var(--separator);
    display: flex;
    flex-direction: column;
  }
  .tlbar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
    padding: 5px 10px;
    border-bottom: 1px solid var(--separator);
  }
  .spacer {
    flex: 1;
  }
  .zoomers {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
  }
  .zoom {
    width: 110px;
  }
  .hint {
    margin-right: 8px;
    white-space: nowrap;
  }
  @media (max-width: 1300px) {
    .hint {
      display: none;
    }
  }
  button.on {
    color: var(--accent-ink);
  }
  .shuttle {
    font-size: 11px;
    color: var(--accent-ink);
  }
  .timeline {
    min-width: 0;
    max-height: 45vh;
    overflow-y: auto;
    padding: 0 0 6px;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 12px;
    border-top: 1px solid var(--separator);
    font-size: 12px;
  }
  .err {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--red);
  }
  .status .icon {
    margin-left: auto;
  }
</style>
