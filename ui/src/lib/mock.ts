// Mock backend for the UI outside Tauri (Vite dev server, Browser pane, node tests).
// Browser scenarios via the query string, e.g. `?screen=denied`, `?state=recording` (with
// `&elapsed=0` to start the clock at zero), `?notice=source_lost`, `?saved=1`, `?camera=1` (a
// camera chosen). Exports offer what the macOS helpers encode; `?helpers=full` offers the Windows
// and Linux set (x264, x265, gifski).

import places from './places.json' with { type: 'json' };
import { locate, starts, type Clip, type Doc, type EditOp, type KeptTake, type Sound, type Zoom } from './editor.ts';
import { MOCK_STICKERS, mockEffect, mockMap } from './mockeffects.ts';
import { pictureSize, pictureSpot, type Picture } from './pictures.ts';
import { SOUND_EFFECTS } from './effects.ts';
import type { Asked, Speech, SpeechStatus } from './speech.ts';
import type { Transition } from './transitions.ts';
import type {
  Background,
  GradientStop,
  CapabilitiesDto,
  DevicesDto,
  DisplayInfo,
  ExportSizeDto,
  NoticeDto,
  PermissionStatus,
  PermissionsDto,
  RecorderSettings,
  RecordingState,
  RecoveryReportDto,
  SourceList,
  SourceSpecDto,
  CanvasDto,
  WindowInfo,
} from './types.ts';
import { busEmit } from './bus.ts';
import { aspectRatio, containFit, ratioOf, referenceCanvasSize } from './geometry.ts';
import { rgbaToCss } from './backgrounds.ts';
import { sourceSizePx } from './sources.ts';

function scenario(): URLSearchParams {
  try {
    return new URLSearchParams(globalThis.location?.search ?? '');
  } catch {
    return new URLSearchParams();
  }
}

const q = scenario();
const status = (name: string, fallback: PermissionStatus): PermissionStatus => {
  const v = q.get(name);
  return v === 'granted' || v === 'denied' || v === 'not_determined' || v === 'restricted' || v === 'unknown' ? v : fallback;
};

const displays: DisplayInfo[] = [
  { id: '1', name: 'Built-in Retina Display', frame_pt: { x: 0, y: 0, w: 1512, h: 982 }, scale: 2, size_px: { w: 3024, h: 1964 }, is_main: true },
  { id: '2', name: 'Samsung Odyssey G9', frame_pt: { x: 1512, y: 0, w: 3840, h: 1080 }, scale: 2, size_px: { w: 7680, h: 2160 }, is_main: false },
];

const app = (pid: number, bundle_id: string) => ({ pid, bundle_id });
const windows: WindowInfo[] = [
  { id: 101, title: 'simple-capture — README.md', app_name: 'Code', app: app(501, 'com.microsoft.VSCode'), frame_pt: { x: 60, y: 60, w: 1100, h: 760 }, display: '1', on_screen: true, layer: 0, z_index: 0 },
  { id: 102, title: 'Docs', app_name: 'Safari', app: app(502, 'com.apple.Safari'), frame_pt: { x: 300, y: 140, w: 1100, h: 800 }, display: '1', on_screen: true, layer: 0, z_index: 1 },
  { id: 103, title: '', app_name: 'Terminal', app: app(503, 'com.apple.Terminal'), frame_pt: { x: 1700, y: 120, w: 900, h: 600 }, display: '2', on_screen: true, layer: 0, z_index: 2 },
  { id: 104, title: 'Notes', app_name: 'Notes', app: app(504, 'com.apple.Notes'), frame_pt: { x: 2800, y: 80, w: 220, h: 900 }, display: '2', on_screen: true, layer: 0, z_index: 3 },
  { id: 105, title: 'Hidden', app_name: 'Mail', app: app(505, 'com.apple.mail'), frame_pt: { x: 0, y: 0, w: 800, h: 600 }, display: '1', on_screen: false, layer: 0, z_index: 4 },
];

const sources: SourceList = {
  displays,
  windows,
  apps: [
    { app: app(501, 'com.microsoft.VSCode'), name: 'Code' },
    { app: app(502, 'com.apple.Safari'), name: 'Safari' },
    { app: app(503, 'com.apple.Terminal'), name: 'Terminal' },
    { app: app(504, 'com.apple.Notes'), name: 'Notes' },
  ],
};

const devices: DevicesDto = {
  cameras: [
    { id: 'cam-1', name: 'FaceTime HD Camera', model_id: null, is_default: true, kind_hint: 'builtin' },
    { id: 'cam-2', name: 'iPhone Camera', model_id: null, is_default: false, kind_hint: 'continuity' },
  ],
  mics: [
    { id: 'mic-1', name: 'MacBook Pro Microphone', model_id: null, is_default: true, kind_hint: 'builtin' },
    { id: 'mic-2', name: 'Shure MV7', model_id: null, is_default: false, kind_hint: 'usb' },
  ],
};

let settings: RecorderSettings = {
  source: { kind: 'display', display_id: '1' },
  canvas: { aspect: 'original', background: { kind: 'solid', color: [0.07, 0.07, 0.08, 1] }, background_image: null },
  camera: q.get('camera') ? 'cam-1' : null,
  mic: 'mic-1',
  system_audio: 'off',
  fps: 30,
  resolution: 'native',
  cursor: true,
  click_highlight: false,
  camera_key: {
    t_rec_ns: 0,
    visible: true,
    shape: 'circle',
    corner_radius: 0,
    center_norm: { x: 0.91, y: 0.84 },
    size_norm: 0.26,
    zoom: 1,
    pan_norm: { x: 0, y: 0 },
    mirror: false,
    border: null,
    shadow: null,
    easing: 'linear',
  },
  preview_shown: true,
  countdown_s: 3,
  delete_raw_after_export: false,
  debug_overlay: false,
};

const permissions: PermissionsDto = {
  screen: status('screen', 'granted'),
  camera: status('camera', 'not_determined'),
  mic: status('mic', 'not_determined'),
  keyboard: status('keyboard', 'not_determined'),
};

const capabilities: CapabilitiesDto = {
  system_picker: true,
  application_source: true,
  app_audio: true,
  show_clicks: q.get('clicks') !== 'off',
  follows_clicks: q.get('os') !== 'linux',
  sees_pointer: true,
  sees_shortcuts: true,
  mic_modes: true,
  switch_source: true,
  exclusion: 'per_window',
  displays: [
    { display_id: '1', can_60fps_native: true, can_60fps_1x: true },
    { display_id: '2', can_60fps_native: false, can_60fps_1x: true },
  ],
};

const recovery: RecoveryReportDto[] =
  q.get('recovered') === '1'
    ? [{ dir: '~/Movies/simple-capture/Recording 2026-11-18 at 21.04.11.sc', outcome: 'recovered', segments: 2, dropped_segments: [], notes: [] }]
    : [];

const PROJECT_DIR = '~/Movies/simple-capture/Recording 2026-11-19 at 10.00.00.sc';
const NS = 1_000_000_000;

let recState: RecordingState = { state: 'idle' };
let elapsedNs = 0;
let ticker: ReturnType<typeof setInterval> | null = null;

function setState(s: RecordingState) {
  recState = s;
  busEmit('recording-state', s);
}

function startTicker() {
  stopTicker();
  ticker = setInterval(() => {
    elapsedNs += NS;
    if (recState.state === 'recording' || recState.state === 'switching') setState({ state: recState.state, elapsed_ns: elapsedNs });
    busEmit('health', {
      rec_ns: elapsedNs,
      free_disk_bytes: 182_000_000_000,
      tracks: [{ track_id: 'screen', frames: (elapsedNs / NS) * 30, dropped: 0, writer_not_ready: 0, gaps: 0, overlaps: 0, fps: 30, drift_ns: 0 }],
    });
  }, 1000);
}

function stopTicker() {
  if (ticker) clearInterval(ticker);
  ticker = null;
}

const later = (ms: number, fn: () => void) => setTimeout(fn, ms);

function startRecording() {
  elapsedNs = 0;
  setState({ state: 'preparing' });
  later(300, () => {
    setState({ state: 'recording', elapsed_ns: 0 });
    startTicker();
  });
}

function stopRecording() {
  stopTicker();
  setState({ state: 'stopping' });
  later(500, () => setState({ state: 'finalized', project_dir: PROJECT_DIR }));
}

const exports = new Map<string, ReturnType<typeof setInterval>>();
let exportSeq = 0;

function quickExport(size: ExportSizeDto, path = `${PROJECT_DIR.replace(/\.sc$/, '')} ${size}.mp4`): string {
  const id = `export-${++exportSeq}`;
  const total = 30 * Math.max(1, Math.round(elapsedNs / NS) || 12);
  let done = 0;
  busEmit('export-state', { id, state: 'preparing' });
  const t = setInterval(() => {
    done = Math.min(total, done + Math.ceil(total / 12));
    busEmit('export-state', { id, state: 'rendering' });
    busEmit('export-progress', { id, frames_done: done, frames_total: total, fps: 240, eta_s: (total - done) / 240 });
    if (done >= total) {
      clearInterval(t);
      exports.delete(id);
      busEmit('export-state', { id, state: 'finalizing' });
      later(300, () => busEmit('export-state', { id, state: 'done', path }));
    }
  }, 250);
  exports.set(id, t);
  return id;
}

function svgBackground(bg: Background, w: number, h: number): string {
  const stops = (list: GradientStop[]) => list.map((x) => `<stop offset="${x.at}" stop-color="${rgbaToCss(x.color)}"/>`).join('');
  switch (bg.kind) {
    case 'solid':
      return `<rect width="${w}" height="${h}" fill="${rgbaToCss(bg.color)}"/>`;
    case 'linear': {
      const t = (bg.angle_deg * Math.PI) / 180;
      const dx = Math.sin(t) / 2;
      const dy = -Math.cos(t) / 2;
      return `<defs><linearGradient id="g" x1="${0.5 - dx}" y1="${0.5 - dy}" x2="${0.5 + dx}" y2="${0.5 + dy}">${stops(bg.stops)}</linearGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/>`;
    }
    case 'radial':
      return `<defs><radialGradient id="g" cx="${bg.center_norm.x}" cy="${bg.center_norm.y}" r="${bg.radius_norm}">${stops(bg.stops)}</radialGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/>`;
    case 'image':
      return `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#d9b98a"/><stop offset="1" stop-color="#8a5a3c"/></linearGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/>`;
  }
}

function stillUrl(source: SourceSpecDto, canvas: CanvasDto): string {
  const content = sourceSizePx(source, sources, settings.resolution) ?? { w: 1600, h: 1000 };
  const fixed = aspectRatio(canvas.aspect);
  const size = referenceCanvasSize(canvas.aspect, fixed ?? ratioOf(content), [content]);
  const k = 320 / Math.max(size.w, size.h);
  const cw = Math.round(size.w * k);
  const ch = Math.round(size.h * k);
  const dst = containFit({ w: cw, h: ch }, content);
  const html =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${cw}" height="${ch}">` +
    svgBackground(canvas.background, cw, ch) +
    `<rect x="${dst.x}" y="${dst.y}" width="${dst.w}" height="${dst.h}" fill="#dfe3ea"/>` +
    `<rect x="${dst.x}" y="${dst.y}" width="${dst.w}" height="${Math.max(2, dst.h * 0.06)}" fill="#b8bfcc"/>` +
    `<rect x="${dst.x + dst.w * 0.08}" y="${dst.y + dst.h * 0.2}" width="${dst.w * 0.5}" height="${dst.h * 0.08}" rx="2" fill="#9aa3b2"/>` +
    `<rect x="${dst.x + dst.w * 0.08}" y="${dst.y + dst.h * 0.36}" width="${dst.w * 0.75}" height="${dst.h * 0.05}" rx="2" fill="#c4cad4"/>` +
    `<rect x="${dst.x + dst.w * 0.08}" y="${dst.y + dst.h * 0.46}" width="${dst.w * 0.65}" height="${dst.h * 0.05}" rx="2" fill="#c4cad4"/>` +
    `</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(html)}`;
}

function bootScenario() {
  const state = q.get('state');
  const notice = q.get('notice');
  if (state === 'recording' || notice) {
    elapsedNs = Number(q.get('elapsed') ?? 83) * NS;
    later(50, () => {
      setState({ state: 'recording', elapsed_ns: elapsedNs });
      startTicker();
    });
  }
  if (notice) {
    const n: Record<string, NoticeDto> = {
      source_lost: { kind: 'source_lost', segment: 'seg-2' },
      frames_dropping: { kind: 'frames_dropping', track: 'screen', pct: 7.5 },
      switch_failed: { kind: 'switch_failed', error: 'The window closed before the switch', restored: true },
      system_audio_lost: { kind: 'system_audio_lost', error: 'no output device to capture' },
      disk_low: { kind: 'disk_low', bytes_left: 1_800_000_000 },
      stopped_for_sleep: { kind: 'stopped_for_sleep' },
      stopped_for_disk: { kind: 'stopped_for_disk' },
    };
    const dto = n[notice];
    if (dto) later(120, () => busEmit('notice', dto));
  }
  if (q.get('saved') === '1' || notice === 'stopped_for_sleep' || notice === 'stopped_for_disk') {
    later(80, () => {
      setState({ state: 'recording', elapsed_ns: 754 * NS });
      stopTicker();
      setState({ state: 'finalized', project_dir: PROJECT_DIR });
    });
  }
  if (q.get('overlay') === 'switch') later(40, () => busEmit('overlay-context', { purpose: 'switch', display_id: '1' }));
}

type Handler = (args: Record<string, unknown>) => unknown;

const handlers: Record<string, Handler> = {
  get_permissions: () => ({ ...permissions }),
  request_permission: (a) => {
    const key = (a.kind === 'microphone' ? 'mic' : a.kind) as keyof PermissionsDto;
    if (permissions[key] === 'not_determined') permissions[key] = 'granted';
    return permissions[key];
  },
  open_permission_settings: () => null,
  list_displays: () => displays,
  list_sources: () => {
    if (permissions.screen !== 'granted') throw new Error('list_sources needs the Screen Recording grant');
    return sources;
  },
  list_devices: () => devices,
  show_mic_modes: () => null,
  get_settings: () => settings,
  set_settings: (a) => {
    settings = a.settings as RecorderSettings;
    return settings;
  },
  get_capabilities: () => capabilities,
  preview_still: (a) => stillUrl(a.source as SourceSpecDto, a.canvas as CanvasDto),
  choose_background_image: () => '~/Pictures/Wallpapers/Dunes.jpg',
  begin_region_select: () => null,
  begin_pick_mode: () => null,
  open_system_picker: () => null,
  start_recording: () => {
    startRecording();
    return null;
  },
  stop_recording: () => {
    stopRecording();
    return null;
  },
  discard_recording: () => {
    stopTicker();
    setState({ state: 'idle' });
    return null;
  },
  switch_source: () => {
    if (recState.state === 'recording') {
      setState({ state: 'switching', elapsed_ns: elapsedNs });
      later(250, () => setState({ state: 'recording', elapsed_ns: elapsedNs }));
    }
    return null;
  },
  quick_export: (a) => quickExport(a.size as ExportSizeDto),
  cancel_export: (a) => {
    const id = String(a.id);
    const t = exports.get(id);
    if (t) clearInterval(t);
    exports.delete(id);
    busEmit('export-state', { id, state: 'canceled' });
    return null;
  },
  reveal: () => null,
  recovery_report: () => recovery,
  camera_preview: () => null,
  preview_state: () => ({ shown: false, key: settings.camera_key, frame: 0, camera_open: null, take: null }),
  camera_key_live: () => null,
  show_video_effects: () => null,
  bar_drag: () => null,
  editor: (a) => mockEditor(String(a.action ?? 'state'), a),
  app: (a) => mockApp(String(a.action ?? 'about'), a),
};

const S = 1_000_000_000;
const LIB_ROOT = '/Users/me/Movies/simple-capture';
const libItem = (stamp: string, title: string, mins: number, mb: number, camera: boolean, state = 'finalized') => ({
  dir: `${LIB_ROOT}/${stamp} ${title}.sc`,
  title,
  created_at: `${stamp.slice(0, 10)}T${stamp.slice(11).replace(/\./g, ':')}-08:00`,
  state,
  duration_ns: mins * 60 * S,
  edited_ns: 0,
  bytes: mb * 1_000_000,
  has_camera: camera,
  has_sound: true,
  modified_s: 0,
});
const library = [
  libItem('2026-11-21 10.00.00', 'Recording', 1.25, 182, true),
  libItem('2026-11-20 16.12.40', 'Q4 roadmap walkthrough', 7.5, 911, true),
  libItem('2026-11-19 09.03.11', 'Bug repro: export stalls', 0.6, 64, false),
  {
    ...libItem('2026-11-12 14.44.02', 'Onboarding demo', 3.2, 402, true, 'recovered'),
    recovery: { dropped: [{ track_id: 'camera', reason: 'empty file' }], notes: ['segment s1 ended at its last readable frame'] },
  },
  {
    ...libItem('2026-11-08 11.20.00', 'From a newer Mac', 0, 37, false, 'damaged'),
    duration_ns: null,
    unreadable: 'This recording was made by a newer version of simple-capture.',
  },
];
const folderOf = (a: Record<string, unknown>) => library.find((i) => i.dir.endsWith(`/${String(a.name)}`));

const SHORTCUT_ACTIONS: [string, string, string][] = [
  ['record', 'Start or stop recording', 'Alt+Shift+KeyR'],
  ['pause', 'Pause or resume', 'Alt+Shift+KeyP'],
  ['switch', 'Switch source', 'Alt+Shift+KeyS'],
  ['camera', 'Show or hide the camera', 'Alt+Shift+KeyC'],
  ['mark', 'Add a marker', 'Alt+Shift+KeyM'],
  ['open', 'Open the recorder', 'Alt+Shift+KeyO'],
];
const mockShortcuts: Record<string, string> = Object.fromEntries(SHORTCUT_ACTIONS.map(([id, , k]) => [id, k]));
function shortcutRows() {
  const seen = new Map<string, string>();
  return SHORTCUT_ACTIONS.map(([id, label, def]) => {
    const keys = mockShortcuts[id];
    const other = keys ? seen.get(keys) : undefined;
    if (keys && !other) seen.set(keys, label);
    return { id, label, keys, default: def, error: other ? `Also used for “${other}”` : null };
  });
}

// The device link (D6.3): one paired iPhone with two projects and two exported videos.
// `?link=new` starts unpaired, `?link=denied` without Local Network access.
/** What Share… was asked for (ADR-077), for tests. */
export const shared: string[] = [];

const LINK_PHONE = { id: 'a1b2c3d4e5f60718293a4b5c6d7e8f90', name: 'My iPhone', model: 'iPhone', role: 'phone', online: true };
// ADR-076: a Mac paired by typing its code, and this Mac's own sharing switch.
const LINK_MAC = { id: '89abcdef00112233445566778899aabb', name: 'Studio Mac', model: 'Mac14,2', role: 'mac', online: true };
const phoneProjects = [
  { id: 'phone-take-1', name: 'Bike ride.sc', title: 'Bike ride', created_at: '2026-12-01T08:30:00-08:00', duration_ns: 95 * S, bytes: 48_000_000, rev: 'r1', state: 'ready', poster: null },
  { id: 'phone-take-2', name: 'Kitchen demo.sc', title: 'Kitchen demo', created_at: '2026-12-02T18:05:00-08:00', duration_ns: 210 * S, bytes: 130_000_000, rev: 'r7', state: 'ready', poster: null },
];
const phoneExports = [
  { id: 'Bike ride.mp4', name: 'Bike ride.mp4', bytes: 21_000_000, created_at: '2026-12-01T09:00:00-08:00', kind: 'video' },
  { id: 'Loop.gif', name: 'Loop.gif', bytes: 3_400_000, created_at: '2026-12-02T19:00:00-08:00', kind: 'gif' },
];
const link = {
  paired: q.get('link') !== 'new',
  denied: q.get('link') === 'denied',
  running: false,
  pairing: null as Record<string, unknown> | null,
  pairError: null as string | null,
  macPaired: false,
  share: true,
  keep: true,
  remote: true,
  remoteConnected: q.get('remote') === '1',
  codeShared: 0,
  peer: null as Record<string, unknown> | null,
  pulled: new Set<string>(),
  onPhone: new Set<string>(),
  transfer: null as Record<string, unknown> | null,
  timer: null as ReturnType<typeof setInterval> | null,
  result: null as Record<string, unknown> | null,
  projects: {} as Record<string, unknown>,
  exports: {} as Record<string, unknown>,
  /** ADR-091: what another device copies with this Mac (`?served=1` starts one when the sheet opens). */
  served: [] as Record<string, unknown>[],
};
const linkDevices = () =>
  link.running && !link.denied ? [...(link.paired ? [LINK_PHONE] : []), ...(link.macPaired ? [LINK_MAC] : [])] : [];
const linkSnapshot = () => ({
  available: true,
  running: link.running,
  browse: link.running ? (link.denied ? 'denied' : 'ready') : null,
  devices: linkDevices(),
  pairing: link.pairing,
  pair_error: link.pairError,
  sharing: { on: link.share, active: link.share && (link.running || link.keep), port: link.share ? 52000 : null, peer: link.peer, error: null, keep: link.keep, remote: link.remote, remote_connected: link.remote && link.remoteConnected, transfers: link.served },
  projects: link.projects,
  exports: link.exports,
  transfer: link.transfer,
  result: link.result,
});
const linkChanged = () => busEmit('link-changed', linkSnapshot());
const phoneListing = () => ({
  device: LINK_PHONE.id,
  items: phoneProjects.map((p) => ({ ...p, on_mac: link.pulled.has(p.id) ? 'same' : null })),
  error: null,
});
function linkTransfer(t: Record<string, unknown>, total: number, finish: () => Record<string, unknown>) {
  if (link.transfer) throw new Error('Another copy is running. Wait for it or cancel it first.');
  link.transfer = { kind: null, paused: false, done_bytes: 0, total_bytes: total, device: LINK_PHONE.id, ...t };
  link.result = null;
  linkChanged();
  let done = 0;
  link.timer = setInterval(() => {
    done = Math.min(total, done + Math.ceil(total / 4));
    busEmit('link-progress', { ...link.transfer, done_bytes: done, total_bytes: total, bps: 40_000_000 });
    if (done < total) return;
    if (link.timer) clearInterval(link.timer);
    link.timer = null;
    link.transfer = null;
    link.result = { device: LINK_PHONE.id, ok: true, ...finish() };
    linkChanged();
  }, 40);
}

function mockServed() {
  const total = 64_000_000;
  const t = { id: 'push:0f1e2d3c4b5a69788796a5b4c3d2e1f0', dir: 'receiving', kind: 'project', title: 'Bike ride', device: LINK_PHONE.id, from: LINK_PHONE.name, done_bytes: 0, total_bytes: total };
  link.served = [t];
  let done = 0;
  const timer = setInterval(() => {
    done = Math.min(total, done + 4_000_000);
    t.done_bytes = done;
    busEmit('link-serve-progress', { ...t, bps: 16_000_000 });
    if (done < total) return;
    clearInterval(timer);
    link.served = [];
    linkChanged();
  }, 250);
}

/** `?icloud=off|signed-out|none`: the iCloud sheet's other faces; on with one copy otherwise. */
const cloud = {
  on: q.get('icloud') === null,
  items: [
    { name: 'c1', title: 'Whiteboard', created_at: '2026-12-22T10:12:00-08:00', duration_ns: 95e9, device_name: 'Ada’s iPhone', mine: false, copied_at: 1_798_000_000, bytes: 184_000_000, here_bytes: 0, sent_bytes: 184_000_000, in_library: false, other: 'newer', usable: true },
    { name: 'c2', title: 'Weekly update', created_at: '2026-12-20T09:00:00-08:00', duration_ns: 312e9, device_name: 'This Mac', mine: true, copied_at: 1_797_900_000, bytes: 640_000_000, here_bytes: 640_000_000, sent_bytes: 256_000_000, in_library: true, usable: true },
  ] as Record<string, unknown>[],
  running: null as Record<string, unknown> | null,
  last: null as Record<string, unknown> | null,
};
function mockCloud(action: string, a: Record<string, unknown>): unknown {
  if (q.get('icloud') === 'none') return { available: false };
  const run = (op: string, title: string, total: number, finish: () => void) => {
    if (cloud.running) throw new Error(`“${cloud.running.title}” is still being copied.`);
    cloud.running = { op, title, done_bytes: total / 4, total_bytes: total };
    cloud.last = null;
    setTimeout(() => {
      if (!cloud.running) return;
      cloud.running = null;
      cloud.last = { op, title, ok: true };
      finish();
      busEmit('cloud-changed', cloud.last);
    }, 300);
    return null;
  };
  const item = cloud.items.find((i) => i.name === a.item);
  switch (action) {
    case 'cloud_status':
      return cloud.on ? { available: true, on: true, ready: q.get('icloud') !== 'signed-out', items: cloud.items.map((i) => ({ ...i })), running: cloud.running ?? undefined, last: cloud.last ?? undefined } : { available: true, on: false };
    case 'cloud_enable':
      cloud.on = a.on === true;
      return null;
    case 'cloud_put': {
      const it = folderOf(a);
      if (!it) throw new Error('no such recording in the library');
      return run('put', it.title, it.bytes, () => {
        cloud.items = [{ name: `put-${it.title}`, title: it.title, created_at: it.created_at, device_name: 'This Mac', mine: true, copied_at: Date.now() / 1000, bytes: it.bytes, here_bytes: it.bytes, sent_bytes: 0, in_library: true, usable: true }, ...cloud.items];
      });
    }
    case 'cloud_take':
      if (!item) throw new Error('This copy was removed from iCloud.');
      return run('take', String(item.title), Number(item.bytes), () => {
        cloud.items = cloud.items.filter((i) => i !== item);
        busEmit('library-changed', {});
      });
    case 'cloud_cancel':
      cloud.running = null;
      cloud.last = null;
      return null;
    case 'cloud_remove':
      cloud.items = cloud.items.filter((i) => i !== item);
      return null;
    default:
      throw new Error(`unknown app action "${action}"`);
  }
}

function mockLink(action: string, a: Record<string, unknown>): unknown {
  switch (action) {
    case 'link_status':
      return { available: true, on: link.share, keep: link.keep, active: link.share && (link.running || link.keep), browse: link.running ? 'ready' : null, remote: link.remote, remote_connected: link.remote && link.remoteConnected };
    case 'link_open':
      link.running = true;
      if (q.get('served') === '1' && link.share && !link.served.length) mockServed();
      linkChanged();
      return linkSnapshot();
    case 'link_close':
      link.running = !!link.transfer;
      link.pairing = null;
      link.peer = null;
      linkChanged();
      return null;
    case 'link_pair_begin':
      link.pairError = null;
      link.pairing = { mode: 'show', code: '7KQ4M-X2D9P', expires_s: 120 };
      linkChanged();
      later(800, () => {
        if (!link.pairing) return;
        link.pairing = null;
        link.paired = true;
        linkChanged();
      });
      return null;
    case 'link_pair_enter': {
      const typed = String(a.code ?? '').toUpperCase().replace(/[\s-]/g, '');
      if (!/^[0-9A-HJKMNP-TV-Z]{10}$/.test(typed)) {
        link.pairError = 'bad_code';
        linkChanged();
        return null;
      }
      link.pairError = null;
      link.pairing = { mode: 'enter', name: '', expires_s: 120 };
      linkChanged();
      later(400, () => {
        if (!link.pairing) return;
        link.pairing = null;
        link.macPaired = true;
        linkChanged();
      });
      return null;
    }
    case 'link_captures':
      return { available: true, captures: [], phones: {} };
    case 'link_capture_reload':
      return null;
    case 'link_remote':
      link.remote = !!a.on;
      busEmit('remote-peer', { connected: link.remote && link.remoteConnected });
      linkChanged();
      return null;
    case 'link_keep':
      link.keep = !!a.on;
      if (link.keep) link.share = true;
      linkChanged();
      return null;
    case 'link_share_code':
      if (!link.pairing || link.pairing.mode !== 'show') throw new Error('Show a code first; it has expired.');
      link.codeShared++;
      return null;
    case 'link_serve':
      link.share = !!a.on;
      if (!link.share) link.keep = false;
      link.peer = null;
      linkChanged();
      if (link.share)
        later(60, () => {
          if (!link.share) return;
          link.peer = { device: LINK_PHONE.id, name: LINK_PHONE.name, model: LINK_PHONE.model, role: 'phone' };
          link.result = {
            op: 'receive', ok: true, kind: 'export', device: LINK_PHONE.id, from: LINK_PHONE.name, title: 'Beach.mp4', name: 'Beach.mp4',
            path: `${LIB_ROOT}/Beach.mp4`,
          };
          linkChanged();
        });
      return null;
    case 'link_pair_cancel':
      link.pairing = null;
      linkChanged();
      return null;
    case 'link_forget':
      if (a.device === LINK_MAC.id) link.macPaired = false;
      else link.paired = false;
      linkChanged();
      return null;
    case 'link_projects': {
      const l = a.device === LINK_MAC.id ? { device: LINK_MAC.id, items: [], error: null } : phoneListing();
      link.projects = { ...link.projects, [l.device]: l };
      linkChanged();
      return l;
    }
    case 'link_exports': {
      const l = a.device === LINK_MAC.id ? { device: LINK_MAC.id, items: [], error: null } : { device: LINK_PHONE.id, items: phoneExports, error: null };
      link.exports = { ...link.exports, [l.device]: l };
      linkChanged();
      return l;
    }
    case 'link_pull': {
      const p = phoneProjects.find((x) => x.id === a.project);
      if (!p) throw new Error('argument "project": not a project id');
      if (link.pulled.has(p.id)) throw new Error('Already on this Mac');
      linkTransfer({ op: 'pull', id: p.id, title: p.title }, p.bytes, () => {
        const it = libItem(p.created_at.slice(0, 19).replace('T', ' ').replace(/:/g, '.'), p.title, p.duration_ns / 60 / S, Math.round(p.bytes / 1e6), false);
        library.push(it);
        link.pulled.add(p.id);
        busEmit('library-changed', {});
        return { op: 'pull', title: p.title, dir: it.dir };
      });
      return null;
    }
    case 'link_pull_export': {
      const e = phoneExports.find((x) => x.id === a.export);
      if (!e) throw new Error('argument "export": not an export name');
      linkTransfer({ op: 'pull_export', id: e.id, title: e.name }, e.bytes, () => ({
        op: 'pull_export',
        title: e.name,
        name: e.name,
        path: `${LIB_ROOT}/${e.name}`,
      }));
      return null;
    }
    case 'link_save_export': {
      const name = String(a.path).split('/').pop();
      return { path: `${a.folder ?? LIB_ROOT}/${name}` };
    }
    case 'link_push': {
      if (a.kind === 'project') {
        const it = folderOf(a);
        if (!it) throw new Error('no such recording in the library');
        const name = it.dir.split('/').pop()!;
        const already = link.onPhone.has(name);
        linkTransfer({ op: 'push', kind: 'project', id: it.dir, title: it.title }, it.bytes, () => {
          link.onPhone.add(name);
          return { op: 'push', kind: 'project', title: it.title, name, already };
        });
        return null;
      }
      const path = String(a.path ?? `${LIB_ROOT}/Q4 roadmap walkthrough.mp4`);
      const name = path.split('/').pop()!;
      const already = link.onPhone.has(name);
      linkTransfer({ op: 'push', kind: 'export', id: path, title: name }, 18_000_000, () => {
        link.onPhone.add(name);
        return { op: 'push', kind: 'export', title: name, name, already };
      });
      return { path };
    }
    case 'link_cancel':
      if (link.timer) clearInterval(link.timer);
      link.timer = null;
      if (link.transfer) link.result = { ...link.transfer, ok: false, code: 'canceled', message: 'canceled', resumable: true };
      link.transfer = null;
      linkChanged();
      return null;
    default:
      throw new Error(`unknown app action "${action}"`);
  }
}

let mockNotes: unknown = {
  text: 'Welcome. Today I will show how to trim a recording.\n\n1. Open the project.\n2. Press S to split.\n3. Delete the part you do not want.\n\nThank people for watching.',
  font_px: 24,
  lines_per_min: 20,
  follow_recording: true,
};

const recordingDevices: { camera: string | null; mic: string | null } = { camera: 'cam-1', mic: 'mic-1' };

function mockApp(action: string, a: Record<string, unknown> = {}): unknown {
  if (action === 'recording_devices') return { ...recordingDevices };
  if (action === 'switch_device') {
    if (scenario().has('devicefail')) throw new Error('Shure MV7 sent nothing');
    recordingDevices[a.kind as 'camera' | 'mic'] = String(a.id);
    return { ...recordingDevices };
  }
  if (action === 'notes') return mockNotes;
  if (action === 'notes_save') {
    mockNotes = a.notes;
    return null;
  }
  if (action === 'notes_toggle') return { shown: true };
  if (action.startsWith('link_')) return mockLink(action, a);
  if (action.startsWith('cloud_')) return mockCloud(action, a);
  switch (action) {
    case 'about':
      return {
        version: '0.1.0',
        os: 'macos',
        arch: 'aarch64',
        licenses: [
          { title: 'simple-capture', license: 'MIT', note: 'This app.', files: [{ name: 'LICENSE', path: '/LICENSE', html: false }] },
        ],
      };
    case 'license_text':
      return 'MIT License';
    case 'shortcuts':
    case 'shortcuts_pause':
      return shortcutRows();
    case 'shortcut_set': {
      const id = String(a.id);
      const keys = String(a.keys ?? '');
      if (keys && !/(Alt|Control|Super)\+/.test(keys)) throw new Error('Add ⌘, ⌃ or ⌥ so typing doesn’t trigger it');
      mockShortcuts[id] = keys;
      return shortcutRows();
    }
    case 'library':
      return { root: LIB_ROOT, free_bytes: 212_000_000_000, items: library.map((i) => ({ ...i })) };
    case 'library_item':
      return folderOf(a) ?? null;
    case 'library_duplicate': {
      const it = folderOf(a);
      if (!it) throw new Error('no such recording in the library');
      const dir = `${it.dir.replace(/\.sc$/, '')} copy.sc`;
      library.unshift({ ...it, title: `${it.title} copy`, dir });
      busEmit('library-changed', {});
      return { dir };
    }
    case 'library_rename': {
      const it = folderOf(a);
      const title = String(a.title ?? '').trim();
      if (!it) throw new Error('no such recording in the library');
      if (!title) throw new Error('A recording needs a name.');
      it.title = title;
      it.dir = `${LIB_ROOT}/${it.dir.split('/').pop()!.slice(0, 19)} ${title}.sc`;
      return { dir: it.dir };
    }
    case 'library_import': {
      const it = libItem('2026-11-30 09.05.07', 'From the phone', 0.5, 12, true);
      if (library.some((i) => i.dir === it.dir)) throw new Error('Already on this Mac');
      library.push(it);
      return { dir: it.dir };
    }
    case 'library_import_video': {
      const it = libItem('2026-12-04 10.00.00', 'Team demo', 0.8, 20, true);
      if (!library.some((i) => i.dir === it.dir)) library.push(it);
      return { started: true };
    }
    case 'library_import_video_cancel':
      return null;
    case 'library_share': {
      if (!folderOf(a)) throw new Error('no such recording in the library');
      if (!(Number(a.x) >= 0 && Number(a.y) >= 0) || !['library', 'editor'].includes(String(a.window))) throw new Error('argument "x": not a position');
      shared.push(String(a.name));
      return null;
    }
    case 'share_file':
      if (!String(a.path ?? '').startsWith('/')) throw new Error('not a file');
      shared.push(String(a.path));
      return null;
    case 'library_trash': {
      const i = library.findIndex((x) => x.dir.endsWith(`/${String(a.name)}`));
      if (i >= 0) library.splice(i, 1);
      return null;
    }
    default:
      return null;
  }
}

const mockDoc = {
  edl: {
    clips: [
      { id: 'c1', src_in_rec_ns: 0, src_out_rec_ns: 24 * S, speed: { num: 1, den: 1 }, muted: false },
      { id: 'c2', src_in_rec_ns: 30 * S, src_out_rec_ns: 50 * S, speed: { num: 2, den: 1 }, muted: false },
      { id: 'c3', src_in_rec_ns: 52 * S, src_out_rec_ns: 75 * S, speed: { num: 1, den: 1 }, muted: true },
    ],
  },
  text: [
    {
      id: 't1',
      start_tl_ns: 2 * S,
      end_tl_ns: 8 * S,
      layer: 0,
      content: 'Welcome to the demo',
      style: {
        font_family: 'Montserrat',
        size_1080: 72,
        weight: 900,
        italic: false,
        uppercase: false,
        align: 'center',
        line_height: 1.15,
        letter_spacing: 0,
        opacity: 1,
        fill: { solid: [1, 1, 1, 1] },
        outline: { width_1080: 6, color: [0, 0, 0, 1] },
      },
      transform: { center_norm: { x: 0.5, y: 0.78 }, scale: 1, rotation_deg: 0 },
      anim: { in: { kind: 'pop', duration_s: 0.35, easing: 'ease_out' } },
    },
  ],
  camera_layout: { overlays: [{ id: 'cam', track_id: 'camera', keyframes: [{ ...settings.camera_key, t_rec_ns: 0 }, { ...settings.camera_key, t_rec_ns: 40 * S }] }] },
  audio_mix: { mic: { gain_db: -3, muted: false } },
  output: { canvas: { aspect: '16:9', ratio: { num: 16, den: 9 }, fit: 'contain', background: { kind: 'solid', color: [0.07, 0.07, 0.08, 1] } } },
};

let editorTitle = 'Recording';
let playheadNs = 12 * S;
let playTimer: ReturnType<typeof setInterval> | undefined;

function setPlaying(on: boolean) {
  clearInterval(playTimer);
  playTimer = undefined;
  if (!on) return;
  const t0 = performance.now();
  const p0 = playheadNs >= 57 * S ? 0 : playheadNs;
  playTimer = setInterval(() => {
    playheadNs = Math.min(57 * S, p0 + (performance.now() - t0) * 1e6);
    const playing = playheadNs < 57 * S;
    busEmit('editor-playhead', { tl_ns: playheadNs, playing });
    if (!playing) setPlaying(false);
  }, 33);
}
let mockRevision = 3;
const mockMusic: { id: string; name: string; effect?: string }[] = [];
const mockJoined: { start_rec_ns: number; title: string }[] = [];
const MOCK_MUSIC_NS = 20 * S;

type MockDoc = { edl: { clips: Clip[] }; sounds?: Sound[]; pictures?: Picture[]; fades?: { in_ns: number; out_ns: number } };
const addedDoc = () => mockDoc as unknown as MockDoc;
const mockTotal = () => addedDoc().edl.clips.reduce((n, c) => n + Math.floor(((c.src_out_rec_ns - c.src_in_rec_ns) * c.speed.den) / c.speed.num), 0);

let mockRect: { x: number; y: number; w: number; h: number } | null = null;

function emitMockFrame() {
  if (!mockRect) return;
  const r = mockRect;
  const canvas = mockDoc.output.canvas.aspect === '9:16' ? { w: 1080, h: 1920 } : { w: 1920, h: 1080 };
  const f0 = containFit(r, canvas);
  const k = f0.w / canvas.w;
  const pictures = (addedDoc().pictures ?? [])
    .filter((p) => p.start_tl_ns <= playheadNs && playheadNs < p.end_tl_ns)
    .map((p) => {
      const spot = pictureSpot(p, playheadNs);
      const { w, h } = pictureSize({ ...p, size_norm: spot.size }, canvas);
      const a = (spot.rotation_deg * Math.PI) / 180;
      const at = (x: number, y: number) => [(spot.center_norm.x * canvas.w + x * Math.cos(a) - y * Math.sin(a)) * k, (spot.center_norm.y * canvas.h + x * Math.sin(a) + y * Math.cos(a)) * k];
      return { id: p.id, quad: [at(-w / 2, -h / 2), at(w / 2, -h / 2), at(w / 2, h / 2), at(-w / 2, h / 2)] };
    });
  const { clips } = addedDoc().edl;
  const at = locate(clips, starts(clips), playheadNs);
  const clip = at && clips[at.index];
  const { map, screen } = mockMap(clip?.crop, { w: 1920, h: 1080 }, { x: f0.w * 0.05, y: f0.h * 0.05, w: f0.w * 0.9, h: f0.h * 0.9 });
  busEmit('editor-frame', {
    text: [],
    pictures,
    native: false,
    canvas_px: canvas,
    rect: { x: r.x + f0.x, y: r.y + f0.y, w: f0.w, h: f0.h },
    camera: null,
    screen,
    screen_map: map,
    rec_ns: at ? at.rec_ns : 0,
  });
}

function mockAdd(action: string, a: Record<string, unknown>): unknown {
  const doc = addedDoc();
  const added = (item: Record<string, string>) => {
    mockRevision += 1;
    busEmit('editor-doc', { doc: JSON.parse(JSON.stringify(mockDoc)), revision: mockRevision, can_undo: true, can_redo: false });
    busEmit('editor-add', { state: 'added', item });
    emitMockFrame();
    return { state: 'added', item };
  };
  const total = mockTotal();
  if (action === 'add_cancel') return null;
  if (action === 'add_asset') return { file: 'assets/picture-2.png' };
  if (action === 'add_picture' || action === 'add_video' || action === 'add_sticker') {
    const id = `picture-${(doc.pictures ?? []).length + 1}`;
    const start = Math.min(playheadNs, total - S);
    const p: Picture = { id, file: 'assets/picture-1.png', px: { w: 800, h: 400 }, start_tl_ns: start, end_tl_ns: Math.min(start + 5 * S, total), layer: 0, center_norm: { x: 0.5, y: 0.5 }, size_norm: 0.5, rotation_deg: 0, opacity: 1, corner_radius: 0, fade_ns: 300_000_000 };
    if (action === 'add_sticker') Object.assign(p, { px: { w: 1024, h: 1024 }, size_norm: 0.3, sticker: String(a.id) });
    if (action === 'add_video') {
      busEmit('editor-add', { state: 'adding', name: 'Beach.mp4', fraction: 0.4 });
      Object.assign(p, { px: { w: 1920, h: 1080 }, fade_ns: 0, film: { track_id: 'film-1', src_in_ns: 0, speed: { num: 1, den: 1 } } });
    }
    doc.pictures = [...(doc.pictures ?? []), p];
    return added({ picture: id });
  }
  const sound = (track: string, at: number, extra: Partial<Sound>) => {
    const id = `sound-${track}`;
    doc.sounds = [...(doc.sounds ?? []), { id, track_id: track, start_tl_ns: at, src_in_ns: 0, src_out_ns: Math.min(MOCK_MUSIC_NS, total - at), ...extra }];
    return added({ sound: id });
  };
  if (action === 'add_music') {
    const track = `music-${mockMusic.length + 1}`;
    mockMusic.push({ id: track, name: 'Morning Walk' });
    busEmit('editor-add', { state: 'adding', name: 'Morning Walk' });
    return sound(track, playheadNs, { fade_out_ns: 2 * S, duck_db: 12 });
  }
  if (action === 'add_effect') {
    const effect = SOUND_EFFECTS.find((s) => s.id === a.id);
    if (!effect) throw new Error('no such sound effect');
    const track = `effect-${effect.id}`;
    if (!mockMusic.some((m) => m.id === track)) mockMusic.push({ id: track, name: effect.name, effect: effect.id });
    return sound(track, playheadNs, { src_out_ns: S });
  }
  const from = library.find((i) => i.dir === a.project_dir);
  if (!from) throw new Error('no such recording in the library');
  busEmit('editor-add', { state: 'adding', name: from.title });
  if (a.part === 'sound') {
    mockVoices += 1;
    return sound(`voice-${mockVoices}`, Number(a.at_tl_ns), {});
  }
  if (a.part !== 'camera') {
    const start = [...mockJoined].reverse()[0]?.start_rec_ns ?? 75 * S;
    const len = from.duration_ns ?? S;
    mockJoined.push({ start_rec_ns: start, title: from.title });
    const clip: Clip = { id: `joined-${mockJoined.length}`, src_in_rec_ns: start, src_out_rec_ns: start + len, speed: { num: 1, den: 1 }, muted: false };
    if (Number(a.at_tl_ns) <= 0) doc.edl.clips.unshift(clip);
    else doc.edl.clips.push(clip);
  }
  return added({ recording: from.title });
}
type SpeechOp = { op: 'sync_sound'; id: string; src_ns: number; at_tl_ns: number } | { op: 'fit_sound'; id: string; end_tl_ns: number };
const mockSpeeches: { id: string; speech: Speech; duration_ns: number }[] = [];
const MOCK_UNKNOWN = /^(kubernetes|blorptastic)$/i;

const mockSentences = (text: string) =>
  text.split(/\n\s*\n/).flatMap((p) => {
    const all = p.match(/[^.!?]+[.!?]*/g)?.map((x) => x.trim()).filter(Boolean) ?? [];
    return all.map((t, i) => ({ text: t, ends_paragraph: i === all.length - 1 }));
  });

function mockSpoken(a: Asked): { speech: Speech; duration_ns: number } {
  let at = 0;
  const lines = mockSentences(a.text).map((l) => {
    const start = at;
    const words = l.text.split(/\s+/).map((text) => {
      const w = { start_ns: at, end_ns: at + Math.round((0.3 * S) / a.speed), text };
      at = w.end_ns + Math.round((0.05 * S) / a.speed);
      return w;
    });
    const end = at;
    at += S / 5;
    return { start_ns: start, end_ns: end, ends_paragraph: l.ends_paragraph, words };
  });
  return { speech: { ...a, lines }, duration_ns: at };
}

const mockSpeechCaptions = () => mockTexts().filter((t) => (t.caption as { speech?: boolean } | undefined)?.speech);
let mockSpeechCaptioned = -1;

function mockSpeechStatus(): SpeechStatus {
  const heard = new Set((addedDoc().sounds ?? []).map((s) => s.track_id));
  const words = mockSpeeches.filter((t) => heard.has(t.id)).flatMap((t) => t.speech.lines.flatMap((l) => l.words)).length;
  const count = mockSpeechCaptions().length;
  return { words, count, stale: count > 0 && mockSpeechCaptioned !== mockRevision };
}

function mockSync(op: SpeechOp) {
  const doc = addedDoc();
  const s = doc.sounds?.find((x) => x.id === op.id);
  if (!s) return;
  if (op.op === 'fit_sound') {
    s.speed = { num: Math.round(((s.src_out_ns - s.src_in_ns) / (op.end_tl_ns - s.start_tl_ns)) * 1000), den: 1000 };
  } else if (op.src_ns - s.src_in_ns < S / 10) {
    s.start_tl_ns = op.at_tl_ns;
  } else {
    doc.sounds!.push({ ...s, id: `${s.id}-b`, src_in_ns: op.src_ns, start_tl_ns: op.at_tl_ns });
    s.src_out_ns = op.src_ns;
  }
}

function mockSpeech(action: string, a: Record<string, unknown>): unknown {
  const asked = a.asked as Asked;
  const doc = addedDoc();
  switch (action) {
    case 'speech_voices':
      return {
        ready: q.get('speech') !== 'none',
        voices: [
          { id: 'af_heart', name: 'Heart', accent: 'american', woman: true },
          { id: 'am_michael', name: 'Michael', accent: 'american', woman: false },
          { id: 'bf_emma', name: 'Emma', accent: 'british', woman: true },
          { id: 'bm_george', name: 'George', accent: 'british', woman: false },
        ],
      };
    case 'speech_look': {
      const lines = mockSentences(asked.text);
      const words = asked.text.split(/\s+/).map((w) => w.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, ''));
      const taught = new Set(asked.say_as.map((w) => w.word.toLowerCase()));
      return {
        lines,
        guessed: [...new Set(words.filter((w) => MOCK_UNKNOWN.test(w) && !taught.has(w.toLowerCase())))],
        left_out: words.filter((w) => /[^\u0000-\u024f]/.test(w)),
        seconds: mockSpoken(asked).duration_ns / S,
      };
    }
    case 'speech_listen':
      return Number(a.line);
    case 'speech_status':
      return mockSpeechStatus();
    case 'speech_caption': {
      const kept = mockTexts().filter((t) => !mockSpeechCaptions().includes(t));
      const made = (doc.sounds ?? []).flatMap((s) => {
        const line = mockSpeeches.find((t) => t.id === s.track_id)?.speech.lines.find((l) => l.start_ns < s.src_out_ns && l.end_ns > s.src_in_ns);
        if (!line) return [];
        const text = line.words.filter((w) => w.start_ns >= s.src_in_ns && w.end_ns <= s.src_out_ns).map((w) => w.text).join(' ');
        return [{ ...JSON.parse(JSON.stringify(mockTexts()[0] ?? {})), id: `spoken-${s.id}`, start_tl_ns: s.start_tl_ns, end_tl_ns: s.start_tl_ns + s.src_out_ns - s.src_in_ns, content: text, caption: { v: 1, track: 'mic', locale: 'en', words: [], speech: true } }];
      });
      mockTexts().splice(0, mockTexts().length, ...kept, ...made);
      const u = mockCaptionsDocUpdate({ count: made.length });
      mockSpeechCaptioned = mockRevision;
      return u;
    }
    case 'speech_uncaption': {
      const gone = mockSpeechCaptions();
      mockTexts().splice(0, mockTexts().length, ...mockTexts().filter((t) => !gone.includes(t)));
      return mockCaptionsDocUpdate({ count: gone.length });
    }
    case 'speech_add': {
      busEmit('editor-add', { state: 'adding', name: 'Speech', fraction: 0.5 });
      const made = mockSpoken(asked);
      const id = `speech-${mockSpeeches.length + 1}`;
      const before = (doc.sounds ?? []).filter((s) => s.track_id === a.instead);
      doc.sounds = (doc.sounds ?? []).filter((s) => s.track_id !== a.instead);
      mockSpeeches.push({ id, ...made });
      let at = before[0]?.start_tl_ns ?? playheadNs;
      made.speech.lines.forEach((l, i) => {
        doc.sounds!.push({ id: `${id}-${i}`, track_id: id, start_tl_ns: before[i]?.start_tl_ns ?? at, src_in_ns: l.start_ns, src_out_ns: l.end_ns });
        at += l.end_ns - l.start_ns + (l.ends_paragraph ? 0.7 : 0.3) * S;
      });
      mockRevision += 1;
      busEmit('editor-doc', { doc: JSON.parse(JSON.stringify(mockDoc)), revision: mockRevision, can_undo: true, can_redo: false });
      const added = { state: 'added', item: { sound: `${id}-0` } };
      busEmit('editor-add', added);
      if (a.captions) mockSpeech('speech_caption', {});
      return added;
    }
    default:
      return null;
  }
}
let mockTakes: string[] = [];
let mockVoices = 0;
let takeVoice = false;
let takeAt: number | null = null;
let keptTake: KeptTake | null = null;
/** The next take is kept instead of added, as when the disk is full. */
export function mockKeepNextTake() {
  keepNext = true;
}
let keepNext = false;

/** A take recorded from `at` for 4 s: its clip over the camera lane there (ADR-080). */
function mockAddTake(at: number, voice = takeVoice) {
  if (voice) {
    mockVoices += 1;
    const doc = mockDoc as unknown as { sounds?: Sound[] };
    doc.sounds = [
      ...(doc.sounds ?? []),
      { id: `sound-${mockVoices}`, track_id: `voice-${mockVoices}`, start_tl_ns: at, src_in_ns: 0, src_out_ns: 4 * S },
    ];
    mockRevision += 1;
    return;
  }
  const id = `camera-${mockTakes.length + 2}`;
  mockTakes.push(id);
  const d = mockDoc as unknown as {
    edl: { clips: { src_in_rec_ns: number; src_out_rec_ns: number }[] };
    camera_edl?: { clips: Record<string, unknown>[] } | null;
    camera_layout: { overlays: { id: string; track_id: string; keyframes: unknown[] }[] };
  };
  const total = d.edl.clips.reduce((n, c) => n + c.src_out_rec_ns - c.src_in_rec_ns, 0);
  const len = Math.min(4 * S, total - at);
  const before = at > 0 ? [{ id: `${id}-gap`, src_in_rec_ns: 0, src_out_rec_ns: at, speed: { num: 1, den: 1 }, muted: false, hidden: true }] : [];
  const clip = { id: `${id}-clip`, src_in_rec_ns: 0, src_out_rec_ns: len, speed: { num: 1, den: 1 }, muted: false, source: id };
  d.camera_edl = { clips: [...before, clip] };
  d.camera_layout.overlays.push({ id, track_id: id, keyframes: [{ ...settings.camera_key, t_rec_ns: 0 }] });
  mockRevision += 1;
}

const captionsMock = {
  installed: new Set(['en-US']),
  cached: new Set<string>(),
  busy: false,
};
const MOCK_WORDS: [number, number, string][] = [
  [0.4, 0.8, 'Hi,'],
  [0.85, 1.2, 'this'],
  [1.25, 1.5, 'is'],
  [1.55, 1.9, 'the'],
  [1.95, 2.4, 'demo.'],
  [9.8, 10.2, 'Let’s'],
  [10.25, 10.6, 'look'],
  [10.65, 10.9, 'at'],
  [10.95, 11.4, 'the'],
  [11.45, 12.0, 'editor.'],
];

const mockTexts = () => (mockDoc as unknown as { text: Record<string, unknown>[] }).text;
const mockOutput = () => mockDoc.output as Record<string, unknown>;
const mockCaptionCount = () => mockTexts().filter((t) => 'caption' in t).length;
const mockFingerprint = () => `fp-${mockDoc.edl.clips.map((c) => `${c.src_in_rec_ns}-${c.src_out_rec_ns}`).join('.')}`;

function mockCaptionsDocUpdate(extra: Record<string, unknown>) {
  mockRevision += 1;
  return { doc: JSON.parse(JSON.stringify(mockDoc)), revision: mockRevision, can_undo: true, can_redo: false, ...extra };
}

async function mockCaptions(action: string, a: Record<string, unknown>): Promise<unknown> {
  const mac = q.get('os') !== 'windows' && q.get('os') !== 'linux';
  if (!mac && action === 'captions_status') return { available: false, count: mockCaptionCount(), speech: mockSpeechStatus() };
  if (!mac && action !== 'captions_remove') return { available: false };
  const locale = String(a.locale ?? '');
  const step = (stage: string, fraction?: number) => busEmit('captions-progress', fraction === undefined ? { stage } : { stage, fraction });
  const pause = () => new Promise((r) => setTimeout(r, 5));
  switch (action) {
    case 'captions_status': {
      const marker = mockOutput().captions as { fingerprint?: string } | undefined;
      const count = mockCaptionCount();
      return {
        available: true,
        track: 'mic',
        cached: [...captionsMock.cached].sort(),
        count,
        captions: marker ?? null,
        fingerprint: mockFingerprint(),
        regenerate: count > 0 && !!marker && marker.fingerprint !== mockFingerprint(),
        busy: captionsMock.busy,
        speech: mockSpeechStatus(),
      };
    }
    case 'captions_locales':
      if (q.get('captions') === 'old') return { supported: false, message: 'Captions need macOS 26 or later.' };
      return { supported: true, auto: settings.auto_captions ?? null, locales: ['de-DE', 'en-GB', 'en-US', 'fr-FR'].map((id) => ({ id, installed: captionsMock.installed.has(id) })) };
    case 'captions_auto':
      settings.auto_captions = (a.locale as string | null) ?? null;
      busEmit('settings-changed', settings);
      return null;
    case 'captions_download': {
      if (!['de-DE', 'en-GB', 'en-US', 'fr-FR'].includes(locale)) throw new Error(`Captions aren't available in ${locale}.`);
      captionsMock.busy = true;
      for (const f of [0, 0.5, 1]) {
        step('downloading', f);
        await pause();
      }
      captionsMock.installed.add(locale);
      captionsMock.busy = false;
      const done = { kind: 'download', ok: true, locale };
      busEmit('captions-ready', done);
      return done;
    }
    case 'captions_generate': {
      if (captionsMock.busy) throw new Error('Captions are already being made. Wait for them to finish.');
      if (!captionsMock.installed.has(locale)) throw new Error(`The speech model for ${locale} isn't on this Mac. Download it from Apple first.`);
      captionsMock.busy = true;
      step('reading');
      await pause();
      step('recognizing');
      await pause();
      captionsMock.cached.add(locale);
      captionsMock.busy = false;
      const done = { kind: 'generate', ok: true, locale, track: 'mic', words: MOCK_WORDS.length };
      busEmit('captions-ready', done);
      return done;
    }
    case 'captions_apply': {
      if (!captionsMock.cached.has(locale)) throw new Error(`There is no saved transcript in ${locale} for this recording; generate captions first.`);
      const keep = mockTexts().filter((t) => !('caption' in t));
      const groups = [MOCK_WORDS.slice(0, 5), MOCK_WORDS.slice(5)];
      const vertical = (mockOutput() as { canvas?: { aspect?: string } }).canvas?.aspect === '9:16';
      const items = groups.map((g, i) => ({
        ...JSON.parse(JSON.stringify(mockTexts()[0] ?? {})),
        id: `caption-${i}`,
        start_tl_ns: g[0][0] * S,
        end_tl_ns: g[g.length - 1][1] * S,
        content: g.map((w) => w[2]).join(' '),
        transform: { center_norm: vertical ? { x: 0.42, y: 0.6 } : { x: 0.5, y: 0.86 }, scale: 1, rotation_deg: 0 },
        anim: { in: { kind: 'words', duration_s: 1, easing: 'linear' } },
        caption: { v: 1, track: 'mic', locale, words: g.map(([s0, e0, t]) => [Math.round((s0 - g[0][0]) * S), Math.round((e0 - g[0][0]) * S), t]) },
      }));
      mockTexts().splice(0, mockTexts().length, ...keep, ...items);
      mockOutput().captions = { v: 1, track: 'mic', locale, fingerprint: mockFingerprint() };
      return mockCaptionsDocUpdate({ count: items.length, locale, track: 'mic' });
    }
    case 'captions_remove': {
      const removed = mockCaptionCount();
      mockTexts().splice(0, mockTexts().length, ...mockTexts().filter((t) => !('caption' in t)));
      delete mockOutput().captions;
      return mockCaptionsDocUpdate({ removed });
    }
    default:
      throw new Error(`unknown editor action "${action}"`);
  }
}

/** `?newer=1`: a project from a later version, with something this one can't show. */
const MOCK_NEWER = q.has('newer')
  ? "This project uses music and pictures, which this version of simple-capture can't show or export. Update simple-capture to see everything in it."
  : null;

async function mockSensitive(): Promise<unknown> {
  for (let i = 1; i <= 4; i++) {
    await new Promise((r) => setTimeout(r, 200));
    busEmit('sensitive-progress', { fraction: i / 4 });
  }
  const place = (a: number, b: number, y: number) => ({ start_rec_ns: a * S, end_rec_ns: b * S, rect_norm: { x: 0.2, y, w: 0.18, h: 0.03 } });
  return [
    { kind: 'email', text: 'ana.berg@example.org', places: [place(3, 9, 0.2), place(40, 44, 0.5)] },
    { kind: 'key', text: 'sk-0000000000000000demo', places: [place(10, 16, 0.6)] },
  ];
}

function mockEditor(action: string, a: Record<string, unknown> = {}): unknown {
  if (action.startsWith('captions_')) return mockCaptions(action, a);
  if (action === 'silences') {
    const t = typeof a.threshold_db === 'number' ? a.threshold_db : -44;
    const min = typeof a.min_ms === 'number' ? a.min_ms : 1000;
    const all: [number, number][] = [
      [0, 1.4 * S],
      [9.2 * S, 10.6 * S],
      [21 * S, 23.5 * S],
      [31 * S, 31.8 * S],
      [44 * S, 47 * S],
    ];
    const ranges = all.filter(([x, y]) => y - x >= (min / 1000) * S * (1 + (t + 44) / 30));
    return { ranges, removed_ns: ranges.reduce((n, [x, y]) => n + y - x, 0), duration_ns: 57 * S, threshold_db: t, suggested_db: -44 };
  }
  if (action === 'rename') {
    const t = String(a.title ?? '').trim();
    if (!t) throw new Error('A recording needs a name.');
    editorTitle = t;
    return '/Users/me/Movies/simple-capture/2026-11-21 10.00.00 Recording.sc';
  }
  if (action === 'export_options') {
    const ok = { best: true, fast: true };
    return {
      store: { last_format: 'mp4', per_format: {}, presets: [{ name: 'Web 720p', settings: { format: 'mp4' } }] },
      available:
        q.get('helpers') === 'full'
          ? { video: { h264: ok, hevc: ok, av1: { best: true, fast: false }, vp9: { best: true, fast: false }, vp8: { best: true, fast: false }, prores: ok }, gifski: true }
          : { video: { h264: { best: false, fast: true }, hevc: { best: false, fast: true }, av1: { best: true, fast: false }, vp9: { best: true, fast: false }, vp8: { best: true, fast: false }, prores: ok }, gifski: false },
      recording_fps: 30,
      reference: { w: 3024, h: 1964 },
      ratio: [16, 9],
      default_dir: '/Users/me/Movies/simple-capture',
      places,
      newer: MOCK_NEWER,
    };
  }
  if (action === 'versions') {
    return [40, 95, 2880].map((min) => ({ name: String(min), at: Date.now() - min * 60_000, duration_ns: 57 * S + min * 1e7 }));
  }
  if (action === 'restore_version') return mockEditor('undo');
  if (action === 'sensitive_find') return mockSensitive();
  if (action === 'export_frame') return `/Users/me/Movies/simple-capture/${editorTitle} at 0.12.0.png`;
  if (action === 'export_estimate') {
    const part = (a.range as [number, number] | null) ?? [0, 57 * S];
    const asked = a.settings as { frame?: string; made_for?: string } | null;
    return {
      canvas: asked?.frame === '9:16' ? { w: 1080, h: 1920 } : { w: 3492, h: 1964 },
      notes: asked?.made_for === 'shorts' && asked.frame !== '9:16' ? ['Shorts are vertical or square, so YouTube shows this as a regular video.'] : [],
      fps: 30,
      frames: 1710,
      duration_ns: part[1] - part[0],
      file: '/Users/me/Movies/simple-capture/2026-11-21 10.00.00 Recording.mp4',
      bytes_low: 48_000_000,
      bytes_high: 172_000_000,
      seconds: 26,
      audio: true,
      less_compatible: null,
      too_large_for_fast: false,
      ...((a.settings as { separate?: boolean } | null)?.separate
        ? { file: '/Users/me/Movies/simple-capture/2026-11-21 10.00.00 Recording', files: ['Screen.mp4', 'Camera.mp4', 'Microphone.wav', 'System Audio.wav'] }
        : {}),
    };
  }
  if (action === 'fonts') {
    const face = (file: string, lo: number, hi: number) => ({ file, italic: false, weights: [lo, hi] });
    return {
      bundled: [
        { name: 'Inter', kind: 'Modern', default_weight: 700, weights: [100, 900], static_weights: [100, 900], italic: true, variable: true, faces: [face('Inter[opsz,wght].ttf', 100, 900)] },
        { name: 'Montserrat', kind: 'Geometric', default_weight: 800, weights: [100, 900], static_weights: [100, 900], italic: true, variable: true, faces: [face('Montserrat[wght].ttf', 100, 900)] },
        { name: 'Bebas Neue', kind: 'Poster', default_weight: 400, weights: [400, 400], static_weights: [400], italic: false, variable: false, faces: [face('BebasNeue-Regular.ttf', 400, 400)] },
      ],
      system: ['Helvetica Neue', 'Georgia'],
    };
  }
  if (action === 'state' || action === 'open') {
    return {
      project_dir: '/Users/me/Movies/simple-capture/2026-11-21 10.00.00 Recording.sc',
      title: editorTitle,
      rec_len_ns: 75 * S,
      fps: 30,
      tracks: [
        { id: 'screen', kind: 'screen' },
        { id: 'camera', kind: 'camera' },
        { id: 'mic', kind: 'mic' },
        { id: 'system_audio', kind: 'system_audio' },
        ...mockTakes.flatMap((t, i) => [
          { id: t, kind: 'camera', take: t },
          { id: `mic-${i + 2}`, kind: 'mic', take: t },
        ]),
        ...Array.from({ length: mockVoices }, (_, i) => ({ id: `voice-${i + 1}`, kind: 'voice_over', duration_ns: 4 * S })),
        ...mockMusic.map((m) => ({ ...m, kind: 'music', duration_ns: MOCK_MUSIC_NS })),
        ...mockSpeeches.map((t) => ({ ...t, kind: 'voice_over', name: 'Speech' })),
      ],
      segments: [{ id: 's1', start_rec_ns: 0, end_rec_ns: 75 * S }],
      doc: mockDoc,
      markers: [
        { id: 'm1', tl_ns: 6 * S },
        { id: 'm2', tl_ns: 21 * S, label: 'Intro done' },
      ],
      chapters: { text: '0:00 Intro\n0:21 Intro done', youtube: false },
      kept_take: keptTake,
      has_clicks: true,
      knows_clicks: q.get('os') !== 'linux',
      pointer_apart: true,
      finds_text: true,
      finds_people: q.get('os') !== 'windows' && q.get('os') !== 'linux',
      offer: scenario().has('offer') ? 'This project was changed later on Ada’s iPhone.' : null,
      newer: MOCK_NEWER,
      joined: mockJoined.map((j) => ({ ...j })),
      revision: mockRevision,
      can_undo: true,
      can_redo: false,
      playhead_tl_ns: playheadNs,
      playing: playTimer !== undefined,
      clipboard_ns: 0,
    };
  }
  if (action === 'take_start' || action === 'take_voice') {
    if (takeAt !== null) throw new Error('The camera is already recording.');
    takeVoice = action === 'take_voice';
    takeAt = playheadNs;
    busEmit('editor-take', { state: 'ready', at_tl_ns: takeAt });
    return { at_tl_ns: takeAt };
  }
  if (action === 'take_roll') {
    if (takeAt === null) throw new Error('the camera is not recording');
    setPlaying(true);
    busEmit('editor-take', { state: 'recording', at_tl_ns: takeAt });
    return null;
  }
  if (action === 'take_cancel') {
    takeAt = null;
    setPlaying(false);
    busEmit('editor-take', { state: 'cancelled' });
    return null;
  }
  if (action === 'take_stop') {
    if (takeAt === null) throw new Error('the camera is not recording');
    setPlaying(false);
    if (keepNext) {
      keepNext = false;
      keptTake = { at_tl_ns: takeAt, duration_ns: 4 * S, voice: takeVoice };
      takeAt = null;
      const error = 'The take could not be added. No space left on device.';
      busEmit('editor-take', { state: 'failed', error, kept: true });
      throw new Error(error);
    }
    mockAddTake(takeAt);
    takeAt = null;
    busEmit('editor-take', { state: 'added' });
    return mockEditor('state');
  }
  if (action === 'take_add') {
    if (!keptTake) throw new Error('Nothing was recorded.');
    mockAddTake(keptTake.at_tl_ns, keptTake.voice);
    keptTake = null;
    busEmit('editor-take', { state: 'added' });
    return mockEditor('state');
  }
  if (action === 'take_delete') {
    keptTake = null;
    return mockEditor('state');
  }
  if (action === 'play' || action === 'pause') {
    setPlaying(action === 'play');
    return { playhead_tl_ns: playheadNs, playing: action === 'play' };
  }
  if (action === 'seek') {
    playheadNs = Math.max(0, Math.min(57 * S, Number(a.tl_ns) || 0));
    if (playTimer !== undefined) setPlaying(true);
    emitMockFrame();
    return null;
  }
  if (action === 'export_start') {
    const folder = (a.settings as { separate?: boolean } | null)?.separate;
    return quickExport('reference', `/Users/me/Movies/simple-capture/${editorTitle}${folder ? '' : '.mp4'}`);
  }
  if (action === 'stickers') return MOCK_STICKERS;
  if (action.startsWith('add_')) return mockAdd(action, a);
  if (action.startsWith('speech_')) return mockSpeech(action, a);
  if (action === 'rect' && a.rect && typeof a.rect === 'object') {
    mockRect = a.rect as { x: number; y: number; w: number; h: number };
    emitMockFrame();
    return null;
  }
  if (action === 'sound_fix') {
    (mockDoc as { sound_fix?: unknown }).sound_fix = { even_loudness: a.even_loudness, less_noise: a.less_noise };
    mockRevision += 1;
    return { doc: JSON.parse(JSON.stringify(mockDoc)), revision: mockRevision, can_undo: true, can_redo: false };
  }
  if (action === 'zoom_to_clicks') {
    const zoomed = mockDoc as { zooms?: Zoom[] };
    const made = [4, 15].map((s, i) => ({ id: `auto-${i}`, start_rec_ns: s * S, end_rec_ns: (s + 4) * S, scale: 1.8, focus_norm: { x: 0.3 + i * 0.4, y: 0.4 }, auto: true }));
    zoomed.zooms = [...(zoomed.zooms ?? []).filter((z) => !z.auto), ...made].sort((x, y) => x.start_rec_ns - y.start_rec_ns);
    mockRevision += 1;
    return { doc: JSON.parse(JSON.stringify(mockDoc)), revision: mockRevision, can_undo: true, can_redo: false };
  }
  if (action === 'edit' && a.op && typeof a.op === 'object') {
    const op = JSON.parse(JSON.stringify(a.op)) as { op: string; item?: { id: string }; ids?: string[] };
    mockEffect(mockDoc as unknown as Doc, op as unknown as EditOp);
    const list = (mockDoc as { redactions?: { id: string }[] }).redactions ?? [];
    if (op.op === 'upsert_redaction' && op.item) {
      const i = list.findIndex((r) => r.id === op.item!.id);
      if (i >= 0) list[i] = op.item;
      else list.push(op.item);
    }
    if (op.op === 'delete_redactions') list.splice(0, list.length, ...list.filter((r) => !op.ids?.includes(r.id)));
    const texts = (mockDoc as { text: { id: string }[] }).text;
    if (op.op === 'upsert_text' && op.item) {
      const i = texts.findIndex((t) => t.id === op.item!.id);
      if (i >= 0) texts[i] = op.item;
      else texts.push(op.item);
    }
    if (op.op === 'delete_text') texts.splice(0, texts.length, ...texts.filter((t) => !op.ids?.includes(t.id)));
    (mockDoc as { redactions?: unknown[] }).redactions = list;
    const zoomed = mockDoc as { zooms?: Zoom[] };
    const heard = mockDoc as unknown as { sounds?: Sound[] };
    if (op.op === 'set_pointer') (mockDoc as { pointer?: unknown }).pointer = (op as { style?: unknown }).style;
    if (op.op === 'upsert_sound' && op.item) {
      heard.sounds = [...(heard.sounds ?? []).filter((x) => x.id !== op.item!.id), op.item as unknown as Sound];
    }
    if (op.op === 'delete_sounds') heard.sounds = (heard.sounds ?? []).filter((x) => !op.ids?.includes(x.id));
    if (op.op === 'upsert_zoom' && op.item) {
      zoomed.zooms = [...(zoomed.zooms ?? []).filter((z) => z.id !== op.item!.id), op.item as Zoom].sort((x, y) => x.start_rec_ns - y.start_rec_ns);
    }
    if (op.op === 'delete_zooms') zoomed.zooms = (zoomed.zooms ?? []).filter((z) => !op.ids?.includes(z.id));
    const drawn = mockDoc as { annotations?: { id: string }[] };
    if (op.op === 'upsert_annotation' && op.item) {
      const i = (drawn.annotations ??= []).findIndex((x) => x.id === op.item!.id);
      if (i >= 0) drawn.annotations[i] = op.item;
      else drawn.annotations.push(op.item);
    }
    if (op.op === 'delete_annotations') drawn.annotations = (drawn.annotations ?? []).filter((x) => !op.ids?.includes(x.id));
    const more = addedDoc();
    if (op.op === 'upsert_picture' && op.item) {
      const i = (more.pictures ??= []).findIndex((x) => x.id === op.item!.id);
      if (i >= 0) more.pictures[i] = op.item as unknown as Picture;
      else more.pictures.push(op.item as unknown as Picture);
    }
    if (op.op === 'delete_pictures') more.pictures = (more.pictures ?? []).filter((x) => !op.ids?.includes(x.id));
    if (op.op === 'set_fades') more.fades = op as unknown as { in_ns: number; out_ns: number };
    if (op.op === 'set_transition') {
      const t = (op as { transition?: Transition | null }).transition ?? null;
      for (const c of more.edl.clips) if (op.ids?.includes(c.id)) c.transition = t;
    }
    if (op.op === 'repeat_sound') {
      const s = more.sounds?.find((x) => x.id === (op as { id?: string }).id);
      const len = s ? s.src_out_ns - s.src_in_ns : 0;
      for (let at = (s?.start_tl_ns ?? 0) + len, n = 1; s && at < mockTotal(); at += len, n++) {
        more.sounds!.push({ ...s, id: `${s.id}-${n}`, start_tl_ns: at, src_out_ns: s.src_in_ns + Math.min(len, mockTotal() - at) });
      }
    }
    if (op.op === 'sync_sound' || op.op === 'fit_sound') mockSync(op as unknown as SpeechOp);
    if (op.op === 'set_canvas') (mockDoc as { output: { canvas: unknown } }).output.canvas = (op as unknown as { canvas: unknown }).canvas;
    mockRevision += 1;
    emitMockFrame();
    return { doc: JSON.parse(JSON.stringify(mockDoc)), revision: mockRevision, can_undo: true, can_redo: false };
  }
  return { revision: 3 };
}

export const MOCK_COMMANDS = Object.keys(handlers);

let booted = false;

export function bootMock(): void {
  if (booted) return;
  booted = true;
  bootScenario();
}

export async function mockInvoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const h = handlers[cmd];
  if (!h) throw new Error(`mock: unknown command ${cmd}`);
  return h(args) as T;
}
