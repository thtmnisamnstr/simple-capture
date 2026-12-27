<script lang="ts">
  import { basename, hostOs, kbd, projectUrl, revealLabel, scUrl } from '../lib/format.ts';
  import { api, errorText } from '../lib/api.ts';
  import { onEvent } from '../lib/events.ts';
  import { focusSelect } from '../lib/focus.ts';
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
    soundName,
    soundTracks,
    soundKind,
    soundRate,
    clipRec,
    pictureMap,
    type Adding,
    type Sound,
    recSpan,
    spanClip,
    isHold,
    isNews,
    stepKey,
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
  import { dragCamera, wheelZoom } from '../lib/camera.ts';
  import { PICTURE_SIZE, dragPicture, newLayer, pictureAt, pictureLabel, pictureSpot, shifted, type Picture } from '../lib/pictures.ts';
  import { across, boundsOf, leanOf, onPicture, pictureBox } from '../lib/placed.ts';
  import { remember, remembered } from '../lib/remembered.ts';
  import type { Spot } from '../lib/motion.ts';
  import { LiveView } from '../lib/live.ts';
  import { hashParams } from '../lib/router.ts';
  import { keyCommand, menuCommand, type EditorCommand } from '../lib/editorkeys.ts';
  import type { CameraKey, ExportProgressDto, ExportStateDto } from '../lib/types.ts';
  import Handles from '../components/Handles.svelte';
  import Icon from '../components/Icon.svelte';
  import Timeline, { type ItemLane, type Thumbs } from '../components/editor/Timeline.svelte';
  import DrawOverlay from '../components/editor/DrawOverlay.svelte';
  import Inspector from '../components/editor/Inspector.svelte';
  import ExportSheet from '../components/editor/ExportSheet.svelte';
  import JoinSheet from '../components/editor/JoinSheet.svelte';
  import StickerSheet from '../components/editor/StickerSheet.svelte';
  import EffectSheet from '../components/editor/EffectSheet.svelte';
  import SpeechSheet from '../components/editor/SpeechSheet.svelte';
  import MarkersPanel from '../components/editor/MarkersPanel.svelte';
  import VersionsPanel from '../components/editor/VersionsPanel.svelte';
  import SensitivePanel from '../components/editor/SensitivePanel.svelte';
  import SilencePanel from '../components/editor/SilencePanel.svelte';
  import CaptionsPanel from '../components/editor/CaptionsPanel.svelte';
  import { autoText, CAPTIONS_BUTTON, type CaptionsAuto } from '../lib/captions.ts';
  import { askedOf, overrunText, sayText, speechApi, speechOf, wordsIn, type Asked } from '../lib/speech.ts';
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
    dragText,
    textAt,
    textSpot,
    type FontInfo,
    type TextItemFull,
    type TextStyle,
  } from '../lib/text.ts';
  import { hexToRgba } from '../lib/backgrounds.ts';
  import type { PointF, Rgba } from '../lib/types.ts';

  let st = $state<EditorState | null>(null);
  let doc = $state.raw<Doc | null>(null);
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
  let frame = $state.raw<EditorFrame | null>(null);
  let origin = $state.raw({ left: 0, top: 0 });
  let thumbs = $state<Thumbs | null>(null);
  let cameraThumbs = $state<Thumbs | null>(null);
  let timelineH = $state(150);
  let peaks = $state<Uint8Array | null>(null);
  let micPeaks = $state<Uint8Array | null>(null);
  let systemPeaks = $state<Uint8Array | null>(null);
  let pxPerSec = $state(40);
  let fitted = false;
  const initial = hashParams(window.location.hash);
  let tab = $state<'clip' | 'text' | 'draw' | 'blur' | 'zoom' | 'camera' | 'audio' | 'frame' | 'picture'>((initial.get('tab') as 'clip') ?? 'clip');
  let selectedText = $state<string | null>(initial.get('text'));
  let fonts = $state<FontInfo[]>([]);
  let systemFonts = $state<string[]>([]);
  let itemClipboard: { kind: 'text'; item: TextItemFull } | { kind: 'picture'; item: Picture } | null = null;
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
  type ItemKind = 'blur' | 'zoom' | 'draw' | 'voice' | 'music' | 'effect' | 'picture';
  const isSound = (kind: string | undefined) => kind === 'voice' || kind === 'music' || kind === 'effect';
  let selectedItem = $state<{ kind: ItemKind; id: string } | null>(null);
  const selectedBlur = $derived(selectedItem?.kind === 'blur' ? selectedItem.id : null);
  const selectedDraw = $derived(selectedItem?.kind === 'draw' ? selectedItem.id : null);
  const selectedVoice = $derived(isSound(selectedItem?.kind) ? selectedItem!.id : null);
  const selectedPicture = $derived(selectedItem?.kind === 'picture' ? selectedItem.id : null);
  const selectedZoom = $derived(selectedItem?.kind === 'zoom' ? selectedItem.id : null);
  /** Draw Box is armed: the next drag on the preview's screen picture draws a blur box. */
  let drawingBlur = $state(false);
  let drawDrag = $state<{ x0: number; y0: number; x1: number; y1: number } | null>(null);
  let silenceMarks = $state<[number, number][]>([]);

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
  let joinSheet = $state(false);
  let picker = $state<'sticker' | 'effect' | 'speech' | null>(null);
  /** The speech track the sheet changes; null for new speech. */
  let speechTrack = $state<string | null>(null);
  /** What was typed and isn't on the timeline, by that track, or '' for new speech. */
  let drafts: Record<string, Asked> = {};
  const sheetOpen = $derived(exportSheet || joinSheet || picker !== null);
  let adding = $state<string | null>(null);
  let addedPart = $state<number | null>(null);
  /** Whether the export that runs makes a folder, and the last one made. */
  let toFolder = false;
  let folder = $state<string | null>(null);
  let previewEl: HTMLDivElement | undefined = $state();
  let liveCanvas: HTMLCanvasElement | undefined = $state();
  let timelineEl: HTMLDivElement | undefined = $state();

  const clips = $derived(doc?.edl.clips ?? []);
  const st0 = $derived(starts(clips));
  const duration = $derived(st0[st0.length - 1] ?? 0);
  const fps = $derived(st?.fps ?? 30);
  const takes = $derived(st ? takeIds(st.tracks) : []);
  const sounds = $derived(doc?.sounds ?? []);
  const voices = $derived(soundTracks(st?.tracks ?? [], doc ?? {}));
  const pictures = $derived(doc?.pictures ?? []);
  const pictureSel = $derived(pictures.find((p) => p.id === selectedPicture) ?? null);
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
  const captionLook = $derived((doc?.output as { captions?: { look?: { id: string } } } | undefined)?.captions?.look?.id ?? 'classic');
  const textQuad = $derived(frame?.text?.find((t) => t.id === selectedText) ?? null);
  const pictureQuad = $derived(frame?.pictures?.find((t) => t.id === selectedPicture) ?? null);
  const vertical = $derived(!!frame && Math.abs(frame.canvas_px.w / frame.canvas_px.h - 9 / 16) < 0.01);
  const exporting = $derived(!!exportJob && !!exportState && ['preparing', 'rendering', 'finalizing'].includes(exportState.state));
  const pct = $derived(exportProgress && exportProgress.frames_total > 0 ? Math.round((exportProgress.frames_done / exportProgress.frames_total) * 100) : 0);

  function absorb(u: DocUpdate) {
    if (u.clipboard_ns !== undefined) clipboardNs = u.clipboard_ns;
    if (doc && !isNews(u, revision)) return;
    if (u.doc) doc = u.doc;
    if (u.markers) markers = u.markers;
    if (u.chapters) chapters = u.chapters;
    if (u.revision !== undefined) revision = u.revision;
    if (u.can_undo !== undefined) canUndo = u.can_undo;
    if (u.can_redo !== undefined) canRedo = u.can_redo;
    if (u.playhead_tl_ns !== undefined && !playing && !scrubbing) playhead = u.playhead_tl_ns;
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

  function leaveProject() {
    panel = null;
    looked = null;
    newMarker = null;
    silenceMarks = [];
    exportSheet = joinSheet = false;
    picker = null;
    adding = autoCaptions = toast = error = titleDraft = null;
    if (itemClipboard?.kind === 'picture') itemClipboard = null;
    commands.clear();
    stopShuttle();
    if (seekQueued !== null) cancelAnimationFrame(seekQueued);
    seekQueued = null;
    scrubbing = false;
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
    origin = { left: r.left, top: r.top };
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
        if (o.project_dir !== st?.project_dir) leaveProject();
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
      onEvent('editor-export-sheet', isObject, () => {
        if (!joinSheet && !picker) exportSheet = true;
      }),
      onEvent('editor-add', isObject, (v) => {
        const a = v as unknown as Adding;
        adding = a.state === 'adding' ? `Adding “${a.name}”…` : null;
        addedPart = a.state === 'adding' ? (a.fraction ?? null) : null;
        if (a.state === 'failed') error = a.error ?? null;
        if (a.state === 'added') void showAdded(a);
      }),
      onEvent('editor-command', isObject, (p) => {
        const cmd = menuCommand(p);
        if (cmd && !sheetOpen) commands[cmd]();
      }),
      onEvent('export-progress', isExportProgress, (p) => {
        if (p.id === exportJob) exportProgress = p;
      }),
      onEvent('export-state', isExportState, (s) => {
        if (s.id !== exportJob) return;
        exportState = s;
        if (s.state === 'done') toast = s.path;
        if (s.state === 'done' && toFolder) folder = s.path;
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

  let snapping = $state(remembered('sc.editor.snapping') !== '0');

  function toggleSnapping() {
    snapping = !snapping;
    remember('sc.editor.snapping', snapping ? '1' : '0');
  }

  async function add(p: Promise<unknown>) {
    if (playing) void editor.pause();
    await run(p);
    adding = null;
  }

  async function showAdded({ item }: Adding) {
    const before = error;
    await load();
    error ??= before;
    if (item?.picture) selectItem('picture', item.picture);
    const sound = sounds.find((s) => s.id === item?.sound);
    if (sound) selectItem(soundKind(st?.tracks ?? [], sound), sound.id);
    if (sound && speechOf(st?.tracks ?? [], sound)) {
      const ends = sounds.filter((s) => s.track_id === sound.track_id).map((s) => s.start_tl_ns + soundLen(s));
      toast = overrunText(Math.max(...ends), duration);
    }
    if (item?.recording) toast = `“${item.recording}” is part of this video now (${kbd('⌘Z')} to undo)`;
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
    if (pictureSel && at > pictureSel.start_tl_ns && at < pictureSel.end_tl_ns) {
      void edit({ op: 'split_picture', id: pictureSel.id, at_tl_ns: at });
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
    selectedItem = null;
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
    selectedItem = null;
  }

  function orderText(dir: 1 | -1) {
    if (!textSel) return;
    const layers = textItems.filter((t) => t.id !== textSel.id).map((t) => t.layer);
    if (!layers.length) return;
    const layer = dir > 0 ? Math.max(...layers) + 1 : Math.min(...layers) - 1;
    if (layer === textSel.layer) return;
    textChange({ ...(plainCopy($state.snapshot(textSel)) as TextItemFull), layer });
  }

  function changePicture(item: Picture, coalesce?: string) {
    void edit({ op: 'upsert_picture', item }, coalesce && stepKey(coalesce, item.id));
  }

  function putPicture(item: Picture) {
    changePicture(item);
    selectItem('picture', item.id);
  }

  function deletePicture() {
    if (!selectedPicture) return;
    void edit({ op: 'delete_pictures', ids: [selectedPicture] });
    selectedItem = null;
  }

  function orderPicture(dir: 1 | -1) {
    const others = pictures.filter((p) => p.id !== pictureSel?.id);
    if (pictureSel && others.length) changePicture({ ...($state.snapshot(pictureSel) as Picture), layer: newLayer(others, dir) });
  }

  function duplicatePicture() {
    if (!pictureSel) return;
    const p = $state.snapshot(pictureSel) as Picture;
    const off = (v: number) => (v < 0.9 ? 0.05 : -0.05);
    putPicture({ ...shifted(p, off(p.center_norm.x), off(p.center_norm.y)), id: crypto.randomUUID(), layer: newLayer(pictures, 1) });
  }

  function pastePicture(src: Picture) {
    const total = Math.round(duration);
    const length = src.end_tl_ns - src.start_tl_ns;
    // Over the last stretch when that is where the video ends, as a new picture (`Picture::new`).
    const at = total - playhead < 1e9 ? Math.max(0, total - length) : Math.round(playhead);
    const end = Math.min(at + length, total);
    putPicture({ ...src, id: crypto.randomUUID(), layer: newLayer(pictures, 1), start_tl_ns: at, end_tl_ns: end });
  }

  function copyItem() {
    if (textSel) itemClipboard = { kind: 'text', item: $state.snapshot(textSel) as TextItemFull };
    else if (pictureSel) itemClipboard = { kind: 'picture', item: $state.snapshot(pictureSel) as Picture };
  }

  function pasteItem() {
    if (itemClipboard?.kind === 'text') pasteText(itemClipboard.item);
    else if (itemClipboard) pastePicture(itemClipboard.item);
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

  /** A text or a picture on the preview. */
  type Laid = { what: 'text'; start: TextItemFull } | { what: 'picture'; start: Picture };
  type TDrag = Laid & { kind: 'move' | 'scale' | 'rotate'; x: number; y: number; box: Box };
  let tdrag: TDrag | null = null;

  const placeOf = (d: Laid): Spot => (d.what === 'text' ? textSpot(d.start, playhead) : pictureSpot(d.start, playhead));

  function putAt(d: Laid, at: Partial<Spot>, step: string) {
    if (d.what === 'text') textChange(textAt(d.start, playhead, at), `text-${step}`);
    else changePicture(pictureAt(d.start, playhead, at), `picture-${step}`);
  }

  const quads = (what: Laid['what']) => (what === 'text' ? frame?.text : frame?.pictures) ?? [];

  /** The topmost text or picture under the pointer. */
  function laidUnder(e: PointerEvent): { what: Laid['what']; id: string } | null {
    const p = previewPoint(e);
    if (!p) return null;
    for (const what of ['text', 'picture'] as const) {
      const hit = [...quads(what)].reverse().find((t) => inBox(boxOf(t.quad), p.x, p.y));
      if (hit) return { what, id: hit.id };
    }
    return null;
  }

  function previewPoint(e: PointerEvent | MouseEvent): { x: number; y: number } | null {
    if (!frame) return null;
    return { x: e.clientX - frame.rect.x, y: e.clientY - frame.rect.y };
  }

  function onPreviewDown(e: PointerEvent) {
    if (e.button !== 0 || !frame) return;
    const hit = laidUnder(e);
    if (hit) {
      if (hit.what === 'text' && hit.id !== selectedText) selectText(hit.id);
      if (hit.what === 'picture' && hit.id !== selectedPicture) selectItem('picture', hit.id);
      startLaidDrag(e, 'move', hit.what, hit.id);
    } else {
      selectedText = null;
      selectedItem = null;
      editingText = null;
    }
  }

  function startLaidDrag(e: PointerEvent, kind: TDrag['kind'], what: Laid['what'], id: string | null) {
    const q = quads(what).find((t) => t.id === id);
    const p = previewPoint(e);
    const text = what === 'text' && textItems.find((t) => t.id === id);
    const picture = what === 'picture' && pictures.find((t) => t.id === id);
    if (!q || !p || playing || !(text || picture)) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    const at = { kind, x: p.x, y: p.y, box: boxOf(q.quad) };
    if (text) tdrag = { ...at, what: 'text', start: $state.snapshot(text) as TextItemFull };
    if (picture) tdrag = { ...at, what: 'picture', start: $state.snapshot(picture) as Picture };
  }

  const laidFrames = perFrame<{ of: Laid; at: Partial<Spot>; step: string }>(({ of, at, step }) => putAt(of, at, step));

  function onLaidMove(e: PointerEvent) {
    if (!tdrag || !frame) return;
    const p = previewPoint(e);
    if (!p) return;
    const of = tdrag;
    const s = placeOf(of);
    const r = frame.rect;
    if (tdrag.kind === 'move') {
      const nx = snapPos(s.center_norm.x + (p.x - tdrag.x) / r.w, 8 / r.w);
      const ny = snapPos(s.center_norm.y + (p.y - tdrag.y) / r.h, 8 / r.h);
      guides = { x: nx.guide, y: ny.guide };
      laidFrames.push({ of, at: { center_norm: { x: nx.v, y: ny.v } }, step: 'move' });
    } else if (tdrag.kind === 'scale') {
      const d0 = Math.hypot(tdrag.x - tdrag.box.cx, tdrag.y - tdrag.box.cy);
      const d1 = Math.hypot(p.x - tdrag.box.cx, p.y - tdrag.box.cy);
      const { min, max } = of.what === 'text' ? { min: 0.2, max: 6 } : PICTURE_SIZE;
      const size = Math.min(Math.max(s.size * (d1 / Math.max(d0, 1)), min), max);
      laidFrames.push({ of, at: { size: Math.round(size * 100) / 100 }, step: 'scale' });
    } else {
      const a0 = Math.atan2(tdrag.y - tdrag.box.cy, tdrag.x - tdrag.box.cx);
      const a1 = Math.atan2(p.y - tdrag.box.cy, p.x - tdrag.box.cx);
      const deg = snapAngle(s.rotation_deg + ((a1 - a0) * 180) / Math.PI);
      laidFrames.push({ of, at: { rotation_deg: Math.round(deg * 10) / 10 }, step: 'rot' });
    }
  }

  function onLaidUp() {
    if (!tdrag) return;
    tdrag = null;
    guides = { x: null, y: null };
    laidFrames.flush();
    if (textSel) rememberStyle($state.snapshot(textSel.style) as TextStyle);
    void steps.seal();
  }

  function typing(e: KeyboardEvent): boolean {
    const t = e.target as HTMLElement | null;
    return !!t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable);
  }

  function onkeydown(e: KeyboardEvent) {
    if (sheetOpen || reloading || (typing(e) && e.key !== 'Escape')) return;
    const mod = e.metaKey || e.ctrlKey;
    const k = e.key.toLowerCase();
    const handled = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (mod && k === 'z') return handled(), e.shiftKey ? void redo() : void undo();
    if (mod && k === 'c' && (textSel || pictureSel)) return handled(), copyItem();
    if (mod && k === 'x' && (textSel || pictureSel)) return handled(), copyItem(), textSel ? deleteText() : deletePicture();
    if (mod && k === 'v' && itemClipboard && !selected.length && !range) return handled(), pasteItem();
    if (mod && k === 'd' && (textSel || pictureSel)) return handled(), textSel ? duplicateText() : duplicatePicture();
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
      else if (selectedPicture && !selected.length && !range) deletePicture();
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
    add_picture: () => void (doc && !takeBusy && add(editor.addPicture())),
    add_music: () => void (doc && !takeBusy && add(editor.addMusic())),
    add_video: () => void (doc && !takeBusy && add(editor.addVideo())),
    add_sticker: () => pick('sticker'),
    add_effect: () => pick('effect'),
    add_speech: () => openSpeech(null),
    join_recording: () => {
      if (!doc || takeBusy) return;
      if (playing) void editor.pause();
      joinSheet = true;
    },
    draw: () => armShape(drawing ? null : lastShape),
    zoom_in: () => (pxPerSec = Math.min(pxPerSec * 1.4, 600)),
    zoom_out: () => (pxPerSec = Math.max(pxPerSec / 1.4, 2)),
    snapping: () => toggleSnapping(),
    save_frame: () => void saveFrame(),
    export: () => (exportSheet = true),
  };

  function openSpeech(track: string | null) {
    speechTrack = track;
    pick('speech');
  }

  function speechDraft(track: string | null): Asked | null {
    const speech = st?.tracks.find((t) => t.id === track)?.speech;
    return drafts[track ?? ''] ?? (speech ? askedOf(speech) : null);
  }

  async function addSpeech(asked: Asked, how: { at_markers: boolean; captions: boolean }) {
    const track = speechTrack;
    picker = null;
    drafts[track ?? ''] = asked;
    if (playing) void editor.pause();
    if (await run(speechApi.add(asked, track ? { instead: track } : how))) delete drafts[track ?? ''];
    adding = null;
  }

  function closeSpeech(asked: Asked) {
    if (speechTrack) delete drafts[speechTrack];
    else drafts[''] = asked;
    picker = null;
  }

  function pick(what: 'sticker' | 'effect' | 'speech') {
    if (!doc || takeBusy || adding) return;
    if (playing) void editor.pause();
    picker = what;
  }

  const asset = async () => (await run(editor.addAsset()))?.file ?? null;

  type CamDrag = { corner: [number, number] | null; x: number; y: number; start: CameraKey };
  let camDrag: CamDrag | null = null;
  const camKey = $derived(overlay ? keyAt(overlay.keyframes, camRecNs) : null);

  function camDown(e: PointerEvent, corner: [number, number] | null) {
    if (e.button !== 0 || !camKey || playing || (!corner && laidUnder(e))) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    camDrag = { corner, x: e.clientX, y: e.clientY, start: { ...camKey, zoom: camZoom ?? camKey.zoom } };
    camSeal();
  }

  const camFrames = perFrame<CameraKey>((key) => {
    if (overlay) void edit({ op: 'set_camera_key', overlay_id: overlay.id, key }, stepKey('cam-drag', overlay.id));
  });

  function camMove(e: PointerEvent) {
    if (!camDrag || !frame) return;
    const { start, corner, x, y } = camDrag;
    camFrames.push({ ...start, ...dragCamera(start, corner, e.clientX - x, e.clientY - y, frame.rect, frame.canvas_px) });
  }

  /** The zoom the wheel has reached, ahead of the document until the edit is back. */
  let camZoom: number | null = null;
  let camTimer: ReturnType<typeof setTimeout> | undefined;

  function camSeal() {
    clearTimeout(camTimer);
    camZoom = null;
    camFrames.flush();
    void steps.seal();
  }

  function camUp() {
    if (!camDrag) return;
    camDrag = null;
    camSeal();
  }

  function camWheel(e: WheelEvent) {
    if (!camKey || camDrag) return;
    e.preventDefault();
    camZoom = wheelZoom(camZoom ?? camKey.zoom, e.deltaY);
    camFrames.push({ ...camKey, zoom: camZoom });
    clearTimeout(camTimer);
    camTimer = setTimeout(camSeal, 300);
  }

  const camRect = $derived(frame?.camera ?? null);

  const blurs = $derived(doc?.redactions ?? []);
  const shownBlurs = $derived(blurs.filter((b) => b.start_rec_ns <= recNs && recNs < b.end_rec_ns));
  const blurSel = $derived(blurs.find((b) => b.id === selectedBlur) ?? null);

  const zooms = $derived(doc?.zooms ?? []);
  const zoomSel = $derived(zooms.find((z) => z.id === selectedZoom) ?? null);
  const drawings = $derived(doc?.annotations ?? []);
  const drawSel = $derived(drawings.find((a) => a.id === selectedDraw) ?? null);
  const shownDrawings = $derived(drawings.filter((a) => a.start_rec_ns <= recNs && recNs < a.end_rec_ns));
  const hasSpeech = $derived(sounds.some((s) => speechOf(st?.tracks ?? [], s)));
  function soundLabel(s: Sound): string {
    const speech = speechOf(st?.tracks ?? [], s);
    return (speech && sayText(wordsIn(speech, s))) || soundName(st?.tracks ?? [], s.track_id);
  }
  const soundLane = (list: Sound[]) =>
    list.map((s) => ({
      id: s.id,
      label: soundLabel(s),
      start_tl_ns: s.start_tl_ns,
      end_tl_ns: s.start_tl_ns + soundLen(s),
      src_in_ns: s.src_in_ns,
      rate: soundRate(s),
      peaks: takePeaks[s.track_id] ?? null,
    }));
  const soundsOf = (kind: ItemKind) => soundLane(sounds.filter((s) => soundKind(st?.tracks ?? [], s) === kind));
  const lanes = $derived<ItemLane[]>([
    { kind: 'picture', name: 'Picture', items: pictures.map((p) => ({ id: p.id, label: pictureLabel(p), start_tl_ns: p.start_tl_ns, end_tl_ns: p.end_tl_ns, keys: p.motion?.map((k) => k.at_ns) })) },
    { kind: 'draw', name: 'Draw', items: drawings.map((a) => ({ ...a, label: drawLabel(a.kind) })) },
    { kind: 'zoom', name: 'Zoom', items: zooms.map((z) => ({ ...z, label: zoomLabel(z) })) },
    { kind: 'blur', name: 'Blur', items: blurs.map((b) => ({ ...b, label: blurLabel(b.style) })) },
    { kind: 'voice', name: 'Voice', items: soundsOf('voice') },
    { kind: 'music', name: 'Music', items: soundsOf('music') },
    { kind: 'effect', name: 'Effects', items: soundsOf('effect') },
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
    if (kind === 'picture') {
      const p = pictures.find((x) => x.id === id);
      if (p) changePicture(dragPicture($state.snapshot(p) as Picture, s, e));
      return;
    }
    if (isSound(kind)) {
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
    tab = kind === 'voice' || kind === 'music' || kind === 'effect' ? 'audio' : kind;
    selectedText = null;
    editingText = null;
    selected = [];
    const p = pictures.find((x) => x.id === id);
    if (p && (playhead < p.start_tl_ns || playhead >= p.end_tl_ns)) seek(p.start_tl_ns + Math.min(500_000_000, (p.end_tl_ns - p.start_tl_ns) / 2), true);
    const b = [...blurs, ...zooms, ...drawings].find((x) => x.id === id);
    const first = b ? onTimeline(clips, b)[0] : undefined;
    if (b && first && (recNs < b.start_rec_ns || recNs >= b.end_rec_ns)) seek(first[0] + Math.min(500_000_000, (first[1] - first[0]) / 2), true);
  }

  function addBlur(rect?: Redaction['rect_norm']) {
    if (!doc) return;
    if (playing) void editor.pause();
    const at = locate(clips, st0, Math.min(Math.max(0, playhead), duration - 1));
    if (!at) return;
    const b = newRedaction(crypto.randomUUID(), at.rec_ns, spanClip(clips, at.index, at.rec_ns), rect);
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

  function thumbAt(set: Thumbs | null | undefined, kind: string, rec: number): string | null {
    if (!set) return null;
    const i = Math.floor(rec / 1e6 / set.step_ms);
    return set.ready.has(i) ? `${kind}/${set.step_ms}/${i}.png` : null;
  }
  const projectDir = $derived(st?.project_dir ?? '');
  const ofProject = (path: string) => projectUrl(projectDir, path);
  const zoomThumb = $derived.by(() => {
    const at = thumbAt(thumbs, 'thumb', recNs);
    return at && ofProject(at);
  });

  /** The clip the controls are about, and where in it: the playhead when it is on one of those. */
  const clipHere = $derived(locate(clips, st0, Math.min(playhead, duration - 1)));
  const clipAt = $derived(clipHere ? { id: clips[clipHere.index].id, at: (playhead - clipHere.start) / Math.max(clipHere.end - clipHere.start, 1) } : null);
  const lookedRec = $derived.by(() => {
    const first = clips.find((c) => selected.includes(c.id));
    return !first || (clipAt && selected.includes(clipAt.id)) ? recNs : clipRec(first, 0);
  });
  /** `lookedRec` and the camera's time once they stay put: their pictures take work to make. */
  let still = $state({ rec: 0, camera: 0 });
  $effect(() => {
    const next = { rec: Math.round(lookedRec), camera: camRecNs };
    if (playing) return;
    const t = setTimeout(() => (still = next), 250);
    return () => clearTimeout(t);
  });
  let wholeShows = $state(false);
  const stills = $derived.by(() => {
    const take = overlay && takes.includes(overlay.track_id) ? overlay.track_id : null;
    const screen = thumbAt(thumbs, 'thumb', still.rec);
    const camera = take ? thumbAt(takeThumbs[take], `kthumb/${encodeURIComponent(take)}`, still.camera) : thumbAt(cameraThumbs, 'cthumb', still.camera);
    return {
      whole: wholeShows ? ofProject(`whole/${still.rec}.png`) : null,
      camera: camera && ofProject(camera),
      screenLooks: screen && ofProject(`looks/${screen}`),
      cameraLooks: camera && ofProject(`looks/${camera}`),
    };
  });

  let panDrag: { x: number; y: number; start: Zoom } | null = null;
  const panFrames = perFrame<Zoom>((z) => changeZoom(z, 'zoom-pan'));

  function panDown(e: PointerEvent) {
    if (e.button !== 0 || !zoomSel || laidUnder(e)) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    panDrag = { x: e.clientX, y: e.clientY, start: $state.snapshot(zoomSel) as Zoom };
  }

  function panMove(e: PointerEvent) {
    if (!panDrag || !map) return;
    const by = across(map, e.clientX - panDrag.x, e.clientY - panDrag.y);
    panFrames.push(panZoom(panDrag.start, by.x, by.y));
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

  const map = $derived(pictureMap(frame));

  /** Where the pointer is on the recorded picture, in fractions of it. */
  function onScreen(e: PointerEvent): PointF {
    return map && frame ? onPicture(map, e.clientX - frame.rect.x, e.clientY - frame.rect.y) : { x: 0, y: 0 };
  }

  /** Whether a drag on the preview moves what is selected there. */
  const placing = $derived(!playing && !drawing && !drawingBlur);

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
    const item = { id, ...newSpan(at.rec_ns, spanClip(clips, at.index, at.rec_ns)), kind, ...shape, ...$state.snapshot(drawStyle[kind]) };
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
    const at = onScreen(e);
    drawDrag = { x0: at.x, y0: at.y, x1: at.x, y1: at.y };
  }

  function drawMove(e: PointerEvent) {
    if (!drawDrag) return;
    const at = onScreen(e);
    drawDrag = { ...drawDrag, x1: at.x, y1: at.y };
  }

  function drawUp(e: PointerEvent) {
    const d = drawDrag;
    drawDrag = null;
    if (!d || !map) return;
    const rect = drawnRect({ x: d.x0, y: d.y0 }, onScreen(e));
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
    if (e.button !== 0 || playing || (!corner && laidUnder(e))) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    if (selectedBlur !== b.id) selectItem('blur', b.id);
    blurDrag = { id: b.id, corner, x: e.clientX, y: e.clientY, start: $state.snapshot(b) as Redaction };
  }

  const blurFrames = perFrame<Redaction>((item) => void edit({ op: 'upsert_redaction', item }, `blur-${item.id}`));
  function blurMove(e: PointerEvent) {
    if (!blurDrag || !map) return;
    const s = blurDrag.start;
    const by = across(map, e.clientX - blurDrag.x, e.clientY - blurDrag.y);
    const rect = dragRect(s.rect_norm, by.x, by.y, blurDrag.corner);
    blurFrames.push({ ...s, rect_norm: rect });
  }

  function blurUp() {
    if (!blurDrag) return;
    blurDrag = null;
    blurFrames.flush();
    void steps.seal();
  }

  const part = (r: Redaction['rect_norm']) => `left:${r.x * 100}%;top:${r.y * 100}%;width:${r.w * 100}%;height:${r.h * 100}%`;

  function release() {
    camUp();
    onLaidUp();
    blurUp();
    panUp();
  }
</script>

<svelte:window
  {onkeydown}
  onpointermove={(e) => {
    camMove(e);
    onLaidMove(e);
    blurMove(e);
    panMove(e);
  }}
  onpointerup={release}
  onpointercancel={release}
/>

{#if exportSheet}
  <ExportSheet
    frame={doc?.output.canvas.aspect ?? 'original'}
    onframe={(shape) => edit({ op: 'set_canvas', canvas: { ...doc!.output.canvas, aspect: shape } })}
    range={exportRange}
    cover={doc?.output.cover ?? null}
    oncover={(cover) => edit({ op: 'set_cover', cover })}
    onasset={asset}
    {revision}
    {playhead}
    onclose={() => (exportSheet = false)}
    onstarted={(job, separate) => {
      toFolder = separate;
      exportProgress = null;
      toast = null;
      exportJob = job;
      exportState = { id: job, state: 'preparing' };
    }}
  />
{/if}

{#if picker === 'sticker'}
  <StickerSheet onadd={(id) => void add(editor.addSticker(id))} onclose={() => (picker = null)} />
{:else if picker === 'effect'}
  <EffectSheet onadd={(id) => void add(editor.addEffect(id))} onclose={() => (picker = null)} />
{:else if picker === 'speech'}
  <SpeechSheet draft={speechDraft(speechTrack)} changing={speechTrack !== null} markers={markers.filter((m) => m.tl_ns >= playhead).length} onadd={(asked, how) => void addSpeech(asked, how)} onclose={closeSpeech} />
{/if}

{#if joinSheet && st}
  <JoinSheet open={st.project_dir} {playhead} {duration} onclose={() => (joinSheet = false)} />
{/if}

<div class="editor" inert={reloading}>
  <header class="toolbar" data-tauri-drag-region>
    <div class="title" data-tauri-drag-region>
      {#if titleDraft !== null}
        <input
          class="name-input"
          aria-label="Name"
          maxlength="100"
          bind:value={titleDraft}
          {@attach focusSelect}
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
      <div class={['preview', { native: frame?.native ?? true }]} bind:this={previewEl} role="presentation" onpointerdown={onPreviewDown}>
        {#if frame && !frame.native}
          <canvas
            bind:this={liveCanvas}
            class="live"
            style:left="{frame.rect.x - origin.left}px"
            style:top="{frame.rect.y - origin.top}px"
            style:width="{frame.rect.w}px"
            style:height="{frame.rect.h}px"
          ></canvas>
        {:else}
          <canvas bind:this={liveCanvas} class="live hidden"></canvas>
        {/if}
        {#if frame && guides.x !== null}
          <span class="guide v" style:left="{frame.rect.x - origin.left + guides.x * frame.rect.w}px" style:top="{frame.rect.y - origin.top}px" style:height="{frame.rect.h}px"></span>
        {/if}
        {#if frame && guides.y !== null}
          <span class="guide h" style:top="{frame.rect.y - origin.top + guides.y * frame.rect.h}px" style:left="{frame.rect.x - origin.left}px" style:width="{frame.rect.w}px"></span>
        {/if}
        {#if zoomSel && zoomSel.start_rec_ns <= recNs && recNs < zoomSel.end_rec_ns && frame?.screen && !playing}
          <div
            class="pan"
            style:left="{frame.rect.x - origin.left}px"
            style:top="{frame.rect.y - origin.top}px"
            style:width="{frame.rect.w}px"
            style:height="{frame.rect.h}px"
            role="presentation"
            title="Drag the picture to choose what the zoom shows"
            onpointerdown={panDown}
          ></div>
        {/if}
        {#if pictureQuad && pictureSel && placing && frame}
          {const bx = $derived(boxOf(pictureQuad.quad))}
          <div
            class="tbox"
            style:left="{frame.rect.x - origin.left + bx.cx}px"
            style:top="{frame.rect.y - origin.top + bx.cy}px"
            style:width="{bx.w}px"
            style:height="{bx.h}px"
            style:transform="translate(-50%, -50%) rotate({bx.angle}rad)"
            role="presentation"
            onpointerdown={(e) => startLaidDrag(e, 'move', 'picture', selectedPicture)}
          >
            <Handles ondown={(e) => startLaidDrag(e, 'scale', 'picture', selectedPicture)} />
            <span class="rot" role="presentation" title="Rotate" onpointerdown={(e) => startLaidDrag(e, 'rotate', 'picture', selectedPicture)}></span>
          </div>
        {/if}
        {#if textQuad && textSel && placing && frame}
          {const bx = $derived(boxOf(textQuad.quad))}
          <div
            class="tbox"
            style:left="{frame.rect.x - origin.left + bx.cx}px"
            style:top="{frame.rect.y - origin.top + bx.cy}px"
            style:width="{bx.w + 12}px"
            style:height="{bx.h + 12}px"
            style:transform="translate(-50%, -50%) rotate({bx.angle}rad)"
            role="presentation"
            onpointerdown={(e) => startLaidDrag(e, 'move', 'text', selectedText)}
            ondblclick={() => (editingText = textSel.id)}
          >
            {#if editingText === textSel.id}
              {const short = $derived(Math.min(frame.rect.w, frame.rect.h))}
              <textarea
                class="inline"
                value={textSel.content}
                style:font-family="'{textSel.style.font_family}', system-ui"
                style:font-weight={textSel.style.weight}
                style:font-style={textSel.style.italic ? 'italic' : 'normal'}
                style:font-size="{(textSel.style.size_1080 * short) / 1080 * textSpot(textSel, playhead).size}px"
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
                {@attach focusSelect}
              ></textarea>
            {:else}
              <Handles ondown={(e) => startLaidDrag(e, 'scale', 'text', selectedText)} />
              <span class="rot" role="presentation" title="Rotate" onpointerdown={(e) => startLaidDrag(e, 'rotate', 'text', selectedText)}></span>
            {/if}
          </div>
        {/if}
        {#if frame && map && !playing}
          {const box = $derived(pictureBox(map))}
          <div
            class="onscreen"
            style:left="{frame.rect.x - origin.left}px"
            style:top="{frame.rect.y - origin.top}px"
            style:width="{box.w}px"
            style:height="{box.h}px"
            style:transform={box.css}
          >
            {#each looked?.places ?? [] as p (p.start_rec_ns)}
              <div class="looked" style={part(p.rect_norm)}></div>
            {/each}
            {#each shownBlurs as b (b.id)}
              {const on = $derived(b.id === selectedBlur)}
              <div class={['blurbox', { sel: on }]} style={part(b.rect_norm)} role="presentation" onpointerdown={(e) => blurDown(e, b, null)}>
                {#if on}<Handles ondown={(e, corner) => blurDown(e, b, corner)} />{/if}
              </div>
            {/each}
            {#if drawing || shownDrawings.length}
              <DrawOverlay
                items={shownDrawings}
                selected={selectedDraw}
                {drawing}
                w={box.w}
                h={box.h}
                at={onScreen}
                across={(dx, dy) => across(map, dx, dy)}
                upright={map[0] * map[3] - map[1] * map[2] < 0 ? leanOf(map) : -leanOf(map)}
                onselect={(id) => selectItem('draw', id)}
                onchange={changeDrawing}
                onseal={() => void steps.seal()}
                ondrawn={addDrawing}
              />
            {/if}
            {#if drawingBlur}
              <div
                class="drawarea"
                role="application"
                aria-label="Drawing area: drag across what to hide"
                onpointerdown={drawDown}
                onpointermove={drawMove}
                onpointerup={drawUp}
                onpointercancel={() => (drawDrag = null)}
              >
                {#if drawDrag}
                  {const d = $derived(drawDrag)}
                  <span class="drawn" style={part({ x: Math.min(d.x0, d.x1), y: Math.min(d.y0, d.y1), w: Math.abs(d.x1 - d.x0), h: Math.abs(d.y1 - d.y0) })}></span>
                {/if}
              </div>
            {/if}
          </div>
          {#if blurSel && shownBlurs.includes(blurSel)}
            {const b = $derived(blurSel)}
            {const at = $derived(boundsOf(map, b.rect_norm))}
            <div
              class="blurbar"
              role="toolbar"
              aria-label="Blur box"
              tabindex="-1"
              style:left="{frame.rect.x - origin.left + at.x + at.w / 2}px"
              style:top="{frame.rect.y - origin.top + at.y - 8}px"
              onpointerdown={(e) => e.stopPropagation()}
            >
              <div class="segmented" role="radiogroup" aria-label="Look">
                <button role="radio" aria-checked={b.style === 'pixelate'} onclick={() => void edit({ op: 'upsert_redaction', item: { ...b, style: 'pixelate' } })}>Blur</button>
                <button role="radio" aria-checked={b.style === 'black'} onclick={() => void edit({ op: 'upsert_redaction', item: { ...b, style: 'black' } })}>Black</button>
              </div>
              <button class="plain icon" title="Delete (⌫)" aria-label="Delete blur box" onclick={deleteBlur}><Icon name="trash" size={13} /></button>
            </div>
          {/if}
        {/if}
        {#if camRect && frame?.phone}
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
        {#if camRect && camKey?.visible && !playing}
          <div
            class={['cam', { round: camKey.shape === 'circle' }]}
            style:left="{frame!.rect.x - origin.left + camRect.x}px"
            style:top="{frame!.rect.y - origin.top + camRect.y}px"
            style:width="{camRect.w}px"
            style:height="{camRect.h}px"
            role="presentation"
            onpointerdown={(e) => camDown(e, null)}
            onwheel={camWheel}
          >
            <Handles ondown={camDown} />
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
          aspect={map ? pictureBox(map).w / pictureBox(map).h : 16 / 9}
          thumb={zoomThumb}
          onaddzoom={addZoom}
          onzoomclicks={() => void zoomToClicks()}
          onselectzoom={(id) => selectItem('zoom', id)}
          onzoom={changeZoom}
          ondeletezoom={deleteZoom}
          annotation={drawSel}
          voice={sounds.find((s) => s.id === selectedVoice) ?? null}
          onselectvoice={(id) => {
            const s = sounds.find((x) => x.id === id);
            if (s) selectItem(soundKind(st?.tracks ?? [], s), id);
          }}
          ondeletevoice={deleteVoice}
          onvoice={(item, c) => void edit({ op: 'upsert_sound', item }, c && stepKey(c, item.id))}
          onaddmusic={commands.add_music}
          onaddeffect={commands.add_effect}
          onaddspeech={commands.add_speech}
          onspeech={openSpeech}
          onupdate={absorb}
          {revision}
          {soundLabel}
          picture={pictureSel}
          onaddpicture={commands.add_picture}
          onaddvideo={commands.add_video}
          onaddsticker={commands.add_sticker}
          onasset={asset}
          onseek={(tl) => seek(tl, true)}
          onlook={(open) => (wholeShows = open)}
          {playhead}
          {stills}
          {clipAt}
          people={st.finds_people ?? false}
          onselectpicture={(id) => selectItem('picture', id)}
          onpicture={changePicture}
          onorderpicture={orderPicture}
          onduplicatepicture={duplicatePicture}
          ondeletepicture={deletePicture}
          joined={st.joined}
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
      <CaptionsPanel {revision} onupdate={absorb} look={captionLook} onlook={(id) => edit({ op: 'set_caption_look', id })} onfailed={(text) => (error = text)} onclose={() => openPanel(null)} />
    {/if}
    <div class="tlbar">
      <button class="plain" onclick={split} title="Split at playhead (S)"><Icon name="scissors" size={14} /> Split</button>
      <button class="plain" onclick={() => void hold()} disabled={!doc} title="Keep the picture still at the playhead (H)"><Icon name="pause" size={14} /> Hold</button>
      <button class="plain" onclick={() => void deleteSelection()} disabled={!selected.length && !range} title="Delete selection (⌫)"><Icon name="trash" size={14} /> Delete</button>
      <button class="plain" onclick={() => void copy(true)} disabled={!selected.length && !range} title={`Cut (${kbd('⌘X')})`}>Cut</button>
      <button class="plain" onclick={() => void copy(false)} disabled={!selected.length && !range} title={`Copy (${kbd('⌘C')})`}>Copy</button>
      <button class="plain" onclick={paste} disabled={clipboardNs <= 0} title={`Paste at playhead (${kbd('⌘V')})`}>Paste</button>
      <button class="plain" onclick={addText} title="Add text at the playhead (T)"><Icon name="text" size={14} /> Text</button>
      <button class={['plain', { on: drawing !== null }]} aria-pressed={drawing !== null} onclick={() => armShape(drawing ? null : lastShape)} disabled={!doc} title="Draw an arrow, a box or a highlight on the screen (D)"><Icon name="arrow" size={14} /> Draw</button>
      <button class="plain" onclick={() => addBlur()} disabled={!doc} title="Hide part of the screen from the playhead (B)"><Icon name="blur" size={14} /> Blur</button>
      <button class="plain" onclick={addZoom} disabled={!doc} title="Zoom in on the screen from the playhead (Z)"><Icon name="zoom" size={14} /> Zoom</button>
      <button class="plain" onclick={() => openPanel(panel === 'silences' ? null : 'silences')} aria-expanded={panel === 'silences'} disabled={!doc || takeBusy} title="Find the pauses and cut them out">Remove Silences…</button>
      <button class="plain" onclick={() => openPanel(panel === 'markers' ? null : 'markers')} aria-expanded={panel === 'markers'} disabled={!doc || takeBusy} title="Name the markers and copy them as chapters (M adds one)">Markers…</button>
      {#if mac || hasSpeech}<button class="plain" onclick={() => openPanel(panel === 'captions' ? null : 'captions')} aria-expanded={panel === 'captions'} disabled={!doc || takeBusy} title={mac ? 'Turn the speech into captions on this Mac' : 'Captions from the text of your speech'}>{CAPTIONS_BUTTON}</button>{/if}
      <button
        class="plain"
        onclick={() => openPanel(panel === 'camera' ? null : 'camera')}
        aria-expanded={panel === 'camera'}
        disabled={!doc || takeBusy || !!adding}
        title="Record yourself with the camera from the playhead while the video plays"><Icon name="camera" size={14} /> Record Camera…</button>
      <button
        class="plain"
        onclick={() => openPanel(panel === 'voice' ? null : 'voice')}
        aria-expanded={panel === 'voice'}
        disabled={!doc || takeBusy || !!adding}
        title="Record a voice-over from the playhead while the video plays"><Icon name="mic" size={14} /> Record Voice…</button>
      <select
        class="adder"
        aria-label="Add"
        title="Add a picture, a video, a sticker, music, a sound effect, speech or another recording"
        value=""
        disabled={!doc || takeBusy || !!adding}
        onchange={(e) => {
          const cmd = e.currentTarget.value as EditorCommand;
          e.currentTarget.value = '';
          commands[cmd]();
        }}
      >
        <option value="" disabled hidden>Add…</option>
        <option value="add_picture">Picture…</option>
        <option value="add_video">Video…</option>
        <option value="add_sticker">Sticker or Emoji…</option>
        <option value="add_music">Music…</option>
        <option value="add_effect">Sound Effect…</option>
        <option value="add_speech">Text to Speech…</option>
        <option value="join_recording">Recording…</option>
      </select>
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
      <button class={['plain', { on: snapping }]} aria-pressed={snapping} onclick={toggleSnapping} title="Snap to the playhead, cuts and text edges (N)">Snap</button>
      </span>
    </div>
    <div class="timeline" style:height="{timelineH}px" bind:this={timelineEl}>
      {#if doc}
        <Timeline
          project={projectDir}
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
            if (it) textChange(dragText($state.snapshot(it) as TextItemFull, s, e));
          }}
        />
      {/if}
    </div>
    {#if adding}
      <div class="status" role="status">
        <span>{adding}</span>
        {#if addedPart !== null}
          <progress max="1" value={addedPart}></progress>
          <button class="link" onclick={() => void editor.addCancel()}>Cancel</button>
        {/if}
      </div>
    {/if}
    {#if autoCaptions}<div class="status" role="status"><span>{autoCaptions}</span></div>{/if}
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
            <span>Exported {basename(toast)}.</span>
            <button class="link" onclick={() => api.reveal(toast!)}>{revealLabel()}</button>
            {#if toast !== folder}
              {#if hostOs() === 'macos'}<button class="link" onclick={(e) => appApi.shareFile(toast!, 'editor', shareAt(e)).catch((x) => (error = errorText(x)))}>{SHARE}</button>{/if}
              <button class="link" onclick={() => editor.copyFile(toast!)}>Copy</button>
            {/if}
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
  .onscreen {
    position: absolute;
    transform-origin: 0 0;
    pointer-events: none;
  }
  .drawarea {
    position: absolute;
    inset: 0;
    pointer-events: auto;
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
    pointer-events: auto;
    cursor: grab;
    outline: 1px dashed rgba(255, 255, 255, 0.75);
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  }
  .blurbox.sel {
    outline: 2px solid var(--accent);
  }
  .blurbar {
    position: absolute;
    z-index: 2;
    transform: translate(-50%, -100%);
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
  .tbox {
    position: absolute;
    outline: 1.5px solid var(--yellow);
    cursor: move;
    z-index: 1;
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
  .adder {
    min-width: 0;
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
