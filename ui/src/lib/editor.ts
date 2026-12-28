// The editor's document (mirrors sc_core::edit::Doc), timeline maths that match the Rust edit
// model, and the `editor` command.

import { actionCall } from './api.ts';
import type { Background, CameraKey, FrameStyle, PointF, Rgba } from './types.ts';
import type { StagePhone } from './capture.ts';
import type { Picture } from './pictures.ts';
import type { Transition } from './transitions.ts';
import { rampDone, rampTime, type Crop, type Cutout, type Look, type Ramp } from './effects.ts';
import { mapOf, usable, type PictureMap } from './placed.ts';

export const NS = 1_000_000_000;

export interface Speed { num: number; den: number }
export interface Clip {
  id: string;
  src_in_rec_ns: number;
  src_out_rec_ns: number;
  speed: Speed;
  muted: boolean;
  hidden?: boolean;
  /** On the camera lane, the camera take this clip plays (its camera track id); absent for the
   *  recording's own camera (ADR-080). */
  source?: string | null;
  transition?: Transition | null;
  reversed?: boolean;
  /** How its speed changes around `speed`, which stays its average. */
  ramp?: Ramp | null;
  crop?: Crop | null;
  look?: Look | null;
  cutout?: Cutout | null;
}
export interface CameraOverlay {
  id: string;
  track_id: string;
  keyframes: CameraKey[];
  quarter_turns?: number;
  look?: Look | null;
  cutout?: Cutout | null;
}
interface AudioMixEntry { gain_db: number; muted: boolean; effect?: string | null }
/** The picture that stands for the video: a moment of it or a file in the project; without one
 *  the app chooses. */
export interface Cover { at_tl_ns?: number | null; file?: string | null }
export interface ProjectCanvas {
  aspect: 'original' | '16:9' | '4:3' | '1:1' | '4:5' | '9:16';
  ratio: { num: number; den: number };
  fit: 'contain' | 'cover';
  background: Background;
  frame?: FrameStyle | null;
  screen_above?: number | null;
}

export const SCREEN_ABOVE = { min: 0.25, max: 0.75, start: 0.5 } as const;

export function isStacked(c: ProjectCanvas): boolean {
  return c.screen_above != null && isTall(c);
}

export function isTall(c: ProjectCanvas): boolean {
  const [w, h] = c.aspect === 'original' ? [c.ratio.num, c.ratio.den] : c.aspect.split(':').map(Number);
  return h > w;
}
export interface TextItem {
  id: string;
  start_tl_ns: number;
  end_tl_ns: number;
  layer: number;
  content: string;
  style: Record<string, unknown>;
  transform: { center_norm: PointF; scale: number; rotation_deg: number };
  anim: Record<string, unknown>;
}
export interface PointerStyle {
  shown: boolean;
  size: number;
  smooth: boolean;
  hide_still: boolean;
  click: string;
}

export const POINTER_SIZE = { min: 1, max: 4 };

export function pointerOf(style: PointerStyle | undefined): PointerStyle {
  return { shown: true, size: 1, smooth: false, hide_still: false, click: 'none', ...style };
}

export interface Doc {
  edl: { clips: Clip[] };
  camera_edl?: { clips: Clip[] } | null;
  text: TextItem[];
  redactions?: Redaction[];
  zooms?: Zoom[];
  markers?: Marker[];
  annotations?: Annotation[];
  camera_layout: { overlays: CameraOverlay[] };
  audio_mix: Record<string, AudioMixEntry>;
  sounds?: Sound[];
  pictures?: Picture[];
  fades?: { in_ns: number; out_ns: number };
  sound_fix?: { even_loudness: boolean; less_noise: boolean };
  pointer?: PointerStyle;
  output: { canvas: ProjectCanvas; segment_framing?: Record<string, SegmentFraming> | null; cover?: Cover | null };
}
export interface EditorTrack {
  id: string;
  kind: 'screen' | 'camera' | 'mic' | 'system_audio' | 'device_audio' | 'voice_over' | 'music';
  name?: string | null;
  /** The camera take this track belongs to (its camera track id). */
  take?: string | null;
  effect?: string | null;
  speech?: import('./speech.ts').Speech | null;
  duration_ns?: number | null;
}
export interface Sound {
  id: string;
  track_id: string;
  start_tl_ns: number;
  src_in_ns: number;
  src_out_ns: number;
  fade_in_ns?: number;
  fade_out_ns?: number;
  /** How much quieter it gets while someone speaks. */
  duck_db?: number;
  /** How fast it plays, at the same pitch. */
  speed?: Speed;
}
/** A recording marker where it shows on the edited timeline (Rust `edit::TimelineMarker`). */
export interface TimelineMarker {
  id: string;
  tl_ns: number;
  label?: string | null;
}
export interface Marker { id: string; t_rec_ns: number; label?: string | null }
export interface Chapters { text: string; youtube: boolean }
/** `duration_ns` is null while the take's recording still needs repair. */
export interface KeptTake {
  at_tl_ns: number;
  duration_ns: number | null;
  voice?: boolean;
}
export interface EditorState {
  project_dir: string;
  title: string;
  rec_len_ns: number;
  fps: number;
  tracks: EditorTrack[];
  segments: { id: string; start_rec_ns: number; end_rec_ns: number | null }[];
  doc: Doc;
  /** The recording's markers on the current timeline, sorted by time. */
  markers?: TimelineMarker[];
  chapters?: Chapters;
  kept_take?: KeptTake | null;
  has_clicks?: boolean;
  knows_clicks?: boolean;
  pointer_apart?: boolean;
  finds_text?: boolean;
  /** Whether people can be cut out of their background here. */
  finds_people?: boolean;
  offer?: string | null;
  /** What this version can't show in the project (ADR-103). */
  newer?: string | null;
  /** Where each recording joined to this one starts (ADR-124). */
  joined?: { start_rec_ns: number; title: string }[];
  revision: number;
  can_undo: boolean;
  can_redo: boolean;
  playhead_tl_ns: number;
  playing: boolean;
  clipboard_ns: number;
}
export interface Version {
  name: string;
  at: number;
  duration_ns: number;
}

export interface DocUpdate {
  doc?: Doc;
  markers?: TimelineMarker[];
  chapters?: Chapters;
  revision?: number;
  can_undo?: boolean;
  can_redo?: boolean;
  playhead_tl_ns?: number;
  clipboard_ns?: number;
}

/** An edit's answer and its event bring the same document; only the first to arrive is news. */
export const isNews = (u: DocUpdate, revision: number): boolean => u.revision === undefined || u.revision > revision;

export interface EditorFrame {
  text?: { id: string; quad: [number, number][]; unresolved: number }[];
  pictures?: { id: string; quad: [number, number][] }[];
  native: boolean;
  canvas_px: { w: number; h: number };
  rect: { x: number; y: number; w: number; h: number };
  camera: { x: number; y: number; w: number; h: number } | null;
  screen?: { x: number; y: number; w: number; h: number } | null;
  /** Where the recorded picture lies, turned and cropped; `screen` is the box around it. */
  screen_map?: PictureMap | null;
  rec_ns: number;
  camera_rec_ns?: number | null;
  camera_overlay?: string | null;
  segment?: string | null;
  phone?: StagePhone | null;
}

export function pictureMap(f: EditorFrame | null): PictureMap | null {
  const m = f?.screen_map ?? (f?.screen ? mapOf(f.screen) : null);
  return m && usable(m) ? m : null;
}

interface SegmentFraming { fit: 'contain' | 'cover'; focus_norm: PointF }
type Track = 'screen' | 'camera';
export type EditOp =
  | { op: 'split'; at_tl_ns: number; track?: Track | null }
  | { op: 'set_linked'; linked: boolean }
  | { op: 'upsert_marker'; marker: Marker }
  | { op: 'delete_markers'; ids: string[] }
  | { op: 'slide_clip'; id: string; by_tl_ns: number }
  | { op: 'set_segment_framing'; segment_id: string; framing: SegmentFraming | null }
  | { op: 'trim'; clip_id: string; edge: 'start' | 'end'; rec_ns: number }
  | { op: 'delete_range'; a_tl_ns: number; b_tl_ns: number }
  | { op: 'delete_clips'; ids: string[] }
  | { op: 'delete_ranges'; ranges: [number, number][] }
  | { op: 'duplicate'; ids: string[] }
  | { op: 'move_clip'; id: string; to_index: number }
  | { op: 'set_speed'; ids: string[]; speed: Speed }
  | { op: 'set_muted'; ids: string[]; muted: boolean }
  | { op: 'set_reversed'; ids: string[]; reversed: boolean }
  | { op: 'set_ramp'; ids: string[]; ramp: Ramp | null }
  | { op: 'set_crop'; ids: string[]; crop: Crop | null }
  | { op: 'set_look'; ids: string[]; look: Look | null }
  | { op: 'set_cutout'; ids: string[]; cutout: Cutout | null }
  | { op: 'set_camera_look'; overlay_id: string; look: Look | null }
  | { op: 'set_camera_cutout'; overlay_id: string; cutout: Cutout | null }
  | { op: 'set_camera_turn'; overlay_id: string; quarter_turns: number }
  | { op: 'set_caption_look'; id?: string; like?: string }
  | { op: 'set_voice_effect'; track_id: string; effect: string | null }
  | { op: 'set_cover'; cover: Cover | null }
  | { op: 'split_picture'; id: string; at_tl_ns: number }
  | { op: 'several'; ops: EditOp[] }
  | { op: 'hold'; at_tl_ns: number; len_ns: number }
  | { op: 'set_hold_length'; id: string; len_ns: number }
  | { op: 'set_camera_key'; overlay_id: string; key: CameraKey }
  | { op: 'delete_camera_key'; overlay_id: string; t_rec_ns: number }
  | { op: 'set_camera_static'; overlay_id: string; key: CameraKey }
  | { op: 'set_pointer'; style: PointerStyle }
  | { op: 'set_track_mix'; track_id: string; gain_db: number; muted: boolean }
  | { op: 'set_canvas'; canvas: ProjectCanvas }
  | { op: 'upsert_text'; item: TextItem }
  | { op: 'delete_text'; ids: string[] }
  | { op: 'upsert_sound'; item: Sound }
  | { op: 'delete_sounds'; ids: string[] }
  | { op: 'split_sound'; id: string; at_tl_ns: number }
  | { op: 'repeat_sound'; id: string }
  | { op: 'sync_sound'; id: string; src_ns: number; at_tl_ns: number }
  | { op: 'fit_sound'; id: string; end_tl_ns: number }
  | { op: 'upsert_picture'; item: Picture }
  | { op: 'delete_pictures'; ids: string[] }
  | { op: 'set_transition'; ids: string[]; transition: Transition | null }
  | { op: 'set_fades'; in_ns: number; out_ns: number }
  | { op: 'upsert_redaction'; item: Redaction }
  | { op: 'add_redactions'; items: Redaction[] }
  | { op: 'delete_redactions'; ids: string[] }
  | { op: 'upsert_zoom'; item: Zoom }
  | { op: 'delete_zooms'; ids: string[] }
  | { op: 'upsert_annotation'; item: Annotation }
  | { op: 'delete_annotations'; ids: string[] }
  | { op: 'add_camera_take'; track_id: string; at_tl_ns: number; src_in_rec_ns: number; src_out_rec_ns: number; key?: CameraKey | null };

export type RedactStyle = 'pixelate' | 'black';
export interface Redaction {
  id: string;
  start_rec_ns: number;
  end_rec_ns: number;
  rect_norm: { x: number; y: number; w: number; h: number };
  style: RedactStyle;
}

export interface Suggestion {
  kind: 'email' | 'card' | 'key' | 'password';
  text: string;
  places: Pick<Redaction, 'start_rec_ns' | 'end_rec_ns' | 'rect_norm'>[];
}

export interface Zoom {
  id: string;
  start_rec_ns: number;
  end_rec_ns: number;
  scale: number;
  focus_norm: PointF;
  auto?: boolean;
}

export const ZOOM_MIN = 1.1;
export const ZOOM_MAX = 4;
const ZOOM_DEFAULT = 1.8;
const ZOOM_MIN_NS = 300_000_000;

/** A new zoom at `rec`, three seconds long or to the next zoom or the end of the clip; `null`
 *  where one is already or there is no room. */
export function newZoom(id: string, rec: number, clip: Stretch, zooms: Zoom[]): Zoom | null {
  if (zoomAt(zooms, rec)) return null;
  const before = Math.max(clip.src_in_rec_ns, ...zooms.filter((z) => z.end_rec_ns <= rec).map((z) => z.end_rec_ns));
  const after = Math.min(clip.src_out_rec_ns, ...zooms.filter((z) => z.start_rec_ns > rec).map((z) => z.start_rec_ns));
  let start = Math.round(Math.max(before, Math.min(rec, after - ZOOM_MIN_NS)));
  let end = Math.round(Math.min(after, start + 3 * NS));
  if (clip.reversed) {
    end = Math.round(Math.min(after, Math.max(rec + 1, before + ZOOM_MIN_NS)));
    start = Math.round(Math.max(before, end - 3 * NS));
  }
  if (end - start < ZOOM_MIN_NS) return null;
  return { id, start_rec_ns: start, end_rec_ns: end, scale: ZOOM_DEFAULT, focus_norm: { x: 0.5, y: 0.5 } };
}

export function zoomAt(zooms: Zoom[], rec: number): Zoom | null {
  return zooms.find((z) => z.start_rec_ns <= rec && rec < z.end_rec_ns) ?? null;
}

/** The part of the picture a zoom shows, kept inside it (Rust `zoom::target`). */
export function zoomView(z: Pick<Zoom, 'scale' | 'focus_norm'>): { x: number; y: number; w: number; h: number } {
  const side = 1 / z.scale;
  const edge = (v: number) => Math.min(Math.max(v - side / 2, 0), 1 - side);
  return { x: edge(z.focus_norm.x), y: edge(z.focus_norm.y), w: side, h: side };
}

/** The zoom after its picture was dragged by `dx, dy` (fractions of the whole picture). */
export function panZoom(z: Zoom, dx: number, dy: number): Zoom {
  const v = zoomView(z);
  const c = (at: number, side: number) => Math.min(Math.max(at, side / 2), 1 - side / 2);
  return { ...z, focus_norm: { x: c(v.x + v.w / 2 - dx, v.w), y: c(v.y + v.h / 2 - dy, v.h) } };
}

export const zoomLabel = (z: Pick<Zoom, 'scale'>): string => `Zoom ${z.scale.toFixed(1)}×`;

export type DrawKind = 'arrow' | 'box' | 'highlight';
export interface Annotation {
  id: string;
  start_rec_ns: number;
  end_rec_ns: number;
  kind: DrawKind | (string & {});
  from_norm: PointF;
  to_norm: PointF;
  color: Rgba;
  width_1080: number;
}
/** Which corners a drag moves: `from_to` takes x of `from_norm` and y of `to_norm`. */
export type DrawPart = 'all' | 'from' | 'to' | 'from_to' | 'to_from';

export const DRAW_KINDS = [
  { kind: 'arrow', label: 'Arrow', icon: 'arrow', title: 'Point at something' },
  { kind: 'box', label: 'Box', icon: 'box', title: 'Draw a box around something' },
  { kind: 'highlight', label: 'Highlight', icon: 'highlight', title: 'Tint something like a marker pen' },
] as const;

export const DRAW_COLORS = [
  { name: 'Red', hex: '#ff3b30' },
  { name: 'Orange', hex: '#ff9500' },
  { name: 'Yellow', hex: '#ffd60a' },
  { name: 'Green', hex: '#34c759' },
  { name: 'Blue', hex: '#0a84ff' },
  { name: 'White', hex: '#ffffff' },
  { name: 'Black', hex: '#000000' },
] as const;

export const DRAW_WIDTH = 8;
const DRAW_MIN = 0.01;
const unit = (v: number) => Math.min(Math.max(v, 0), 1);

export function drawnShape(kind: DrawKind, a: PointF, b: PointF): { from_norm: PointF; to_norm: PointF } | null {
  const from = { x: unit(a.x), y: unit(a.y) };
  const to = { x: unit(b.x), y: unit(b.y) };
  const [w, h] = [Math.abs(from.x - to.x), Math.abs(from.y - to.y)];
  const small = kind === 'arrow' ? Math.max(w, h) < DRAW_MIN * 2 : Math.min(w, h) < DRAW_MIN;
  return small ? null : { from_norm: from, to_norm: to };
}

/** `a` moved by `dx, dy` (fractions of the picture) or, with a part, reshaped from there. */
export function reshape(a: Annotation, dx: number, dy: number, part: DrawPart): Annotation {
  const [f, t] = [a.from_norm, a.to_norm];
  if (part === 'all') {
    const by = (p: number, q: number, d: number) => Math.min(Math.max(d, -Math.min(p, q)), 1 - Math.max(p, q));
    const [mx, my] = [by(f.x, t.x, dx), by(f.y, t.y, dy)];
    return { ...a, from_norm: { x: f.x + mx, y: f.y + my }, to_norm: { x: t.x + mx, y: t.y + my } };
  }
  const from = { ...f };
  const to = { ...t };
  (part === 'from' || part === 'from_to' ? from : to).x = unit((part === 'from' || part === 'from_to' ? f : t).x + dx);
  (part === 'from' || part === 'to_from' ? from : to).y = unit((part === 'from' || part === 'to_from' ? f : t).y + dy);
  const kind = a.kind as DrawKind;
  return drawnShape(kind, from, to) ? { ...a, from_norm: from, to_norm: to } : a;
}

export const drawLabel = (kind: Annotation['kind']): string => DRAW_KINDS.find((k) => k.kind === kind)?.label ?? 'Drawing';

export const FRAME_MAX = { padding_1080: 270, radius_1080: 120, shadow: 1 } as const;

export function frameWith(frame: FrameStyle | null | undefined, patch: Partial<FrameStyle>): FrameStyle | null {
  const f = { padding_1080: 0, radius_1080: 0, shadow: 0, ...frame, ...patch };
  return f.padding_1080 > 0 || f.radius_1080 > 0 || f.shadow > 0 ? f : null;
}

export const BLUR_DEFAULT_RECT: Redaction['rect_norm'] = { x: 0.35, y: 0.4, w: 0.3, h: 0.2 };

const BLUR_MIN_SIDE = 0.02;

type Stretch = Pick<Clip, 'src_in_rec_ns' | 'src_out_rec_ns' | 'reversed'>;

/** Three seconds from `rec` on, as `clip` plays them, or to where it ends. */
export function newSpan(rec: number, clip: Stretch): { start_rec_ns: number; end_rec_ns: number } {
  if (clip.reversed) {
    const end = Math.round(Math.max(rec + 1, clip.src_in_rec_ns + 100_000_000));
    return { start_rec_ns: Math.round(Math.max(clip.src_in_rec_ns, end - 3 * NS)), end_rec_ns: end };
  }
  const start = Math.round(Math.max(0, Math.min(rec, clip.src_out_rec_ns - 100_000_000)));
  return { start_rec_ns: start, end_rec_ns: Math.round(Math.min(clip.src_out_rec_ns, start + 3 * NS)) };
}

/** A new blur box from `rec` on, covering `rect` (the middle of the picture by default). */
export function newRedaction(id: string, rec: number, clip: Stretch, rect: Redaction['rect_norm'] = BLUR_DEFAULT_RECT): Redaction {
  return {
    id,
    ...newSpan(rec, clip),
    rect_norm: { ...rect },
    style: 'pixelate',
  };
}

/** The box dragged out from `a` to `b` (normalized, any direction), clamped to the picture;
 *  `null` when either side is under `BLUR_MIN_SIDE` (the phone's `BlurEdits.drawnRect`). */
export function drawnRect(a: { x: number; y: number }, b: { x: number; y: number }): Redaction['rect_norm'] | null {
  const c = (v: number) => Math.min(Math.max(v, 0), 1);
  const x0 = c(Math.min(a.x, b.x));
  const y0 = c(Math.min(a.y, b.y));
  const x1 = c(Math.max(a.x, b.x));
  const y1 = c(Math.max(a.y, b.y));
  if (x1 - x0 < BLUR_MIN_SIDE || y1 - y0 < BLUR_MIN_SIDE) return null;
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

export function blurLabel(style: RedactStyle): string {
  return style === 'black' ? 'Black box' : 'Blur box';
}

const SENSITIVE_LABELS: Record<Suggestion['kind'], string> = {
  email: 'Email address',
  card: 'Card number',
  key: 'Access key',
  password: 'Password',
};
export const sensitiveLabel = (kind: Suggestion['kind']): string => SENSITIVE_LABELS[kind] ?? 'Private text';

export function boxesFor(found: Suggestion[], style: RedactStyle): Redaction[] {
  return found.flatMap((s) => s.places.map((p) => ({ ...p, id: crypto.randomUUID(), style })));
}

export function firstSpan(clips: Clip[], b: Pick<Redaction, 'start_rec_ns' | 'end_rec_ns'>): [number, number] | null {
  return onTimeline(clips, b)[0] ?? null;
}

export interface ItemRow {
  id: string;
  label: string;
  at: number | null;
}

export function itemRows<T extends Pick<Redaction, 'id' | 'start_rec_ns' | 'end_rec_ns'>>(clips: Clip[], items: T[], label: (item: T) => string): ItemRow[] {
  return [...items]
    .sort((a, b) => a.start_rec_ns - b.start_rec_ns)
    .map((it) => ({ id: it.id, label: label(it), at: firstSpan(clips, it)?.[0] ?? null }));
}

/** Where a blur box's recording span shows on the timeline: once per clip that plays it, with a
 *  held frame joined to what is played around it. */
export function onTimeline(clips: Clip[], b: Pick<Redaction, 'start_rec_ns' | 'end_rec_ns'>): [number, number][] {
  const st = starts(clips);
  const out: [number, number][] = [];
  clips.forEach((c, i) => {
    const lo = Math.max(b.start_rec_ns, c.src_in_rec_ns);
    const hi = Math.min(b.end_rec_ns, c.src_out_rec_ns);
    if (hi <= lo) return;
    const [from, to] = [clipTl(c, lo), clipTl(c, hi)].sort((x, y) => x - y);
    const last = out[out.length - 1];
    const joins = i > 0 && (isHold(c) || isHold(clips[i - 1]));
    if (last && joins && last[1] === st[i] && from === 0) last[1] = st[i] + to;
    else out.push([st[i] + from, st[i] + to]);
  });
  return out;
}

/** A box's recording span after its timeline appearance was moved or trimmed to `[s, e)`:
 *  measured in the clip under `s`, across held frames, and kept inside it. */
export function recSpan(clips: Clip[], s: number, e: number): [number, number] | null {
  const st = starts(clips);
  const at = locate(clips, st, s);
  if (!at) return null;
  const start = at.rec_ns;
  let i = at.index;
  while (i + 1 < clips.length && e > st[i + 1]) {
    const next = clips[i + 1];
    const joined = isHold(clips[i]) || isHold(next);
    if (!joined || next.hidden || Math.abs(next.src_in_rec_ns - clips[i].src_out_rec_ns) > HOLD_SRC_NS) break;
    i += 1;
  }
  const c = clips[i];
  if (c.reversed) {
    const [a, b] = [clipEdge(c, Math.min(e - st[i], tlLen(c))), i === at.index ? clipEdge(c, s - st[i]) : c.src_out_rec_ns];
    return [Math.min(a, Math.max(b - 100_000_000, c.src_in_rec_ns)), b];
  }
  const end = isHold(c) ? c.src_out_rec_ns : clipEdge(c, Math.min(e - st[i], tlLen(c)));
  return [start, Math.max(end, Math.min(start + 100_000_000, spanClip(clips, at.index, start).src_out_rec_ns))];
}

/** `r` moved by `dx, dy` or, with `corner`, resized from that corner; kept inside the picture. */
export function dragRect(
  r: Redaction['rect_norm'],
  dx: number,
  dy: number,
  corner: [number, number] | null,
  min = BLUR_MIN_SIDE,
): Redaction['rect_norm'] {
  if (!corner) {
    return { ...r, x: Math.min(Math.max(r.x + dx, 0), 1 - r.w), y: Math.min(Math.max(r.y + dy, 0), 1 - r.h) };
  }
  let [x0, y0, x1, y1] = [r.x, r.y, r.x + r.w, r.y + r.h];
  if (corner[0] < 0) x0 = Math.min(Math.max(x0 + dx, 0), x1 - min);
  else x1 = Math.max(Math.min(x1 + dx, 1), x0 + min);
  if (corner[1] < 0) y0 = Math.min(Math.max(y0 + dy, 0), y1 - min);
  else y1 = Math.max(Math.min(y1 + dy, 1), y0 + min);
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

interface Selection { ids?: string[]; a_tl_ns?: number; b_tl_ns?: number }

const call = actionCall('editor');

/** Times are whole nanoseconds; values worked out from seconds can come out fractional. */
export function wholeNs<T>(v: T): T {
  if (Array.isArray(v)) return v.map(wholeNs) as T;
  if (v && typeof v === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, x] of Object.entries(v)) out[k] = k.endsWith('_ns') && typeof x === 'number' ? Math.round(x) : wholeNs(x);
    return out as T;
  }
  return v;
}

/** The undo-step key for one control on one item. Edits with the same key merge into one undo
 *  step until the step is sealed, so keys never match across items. */
export const stepKey = (control: string, itemId: string): string => `${control}-${itemId}`;

/** Ends undo steps in order: `seal` waits for the last edit `track` saw, so a drag's final edit
 *  lands before the step ends instead of merging into the next drag. */
export function undoSteps(seal: () => Promise<unknown>) {
  let last: Promise<unknown> = Promise.resolve();
  return {
    track<T>(p: Promise<T>): Promise<T> {
      last = p.catch(() => {});
      return p;
    },
    seal(): Promise<void> {
      return last.then(seal).then(
        () => {},
        () => {},
      );
    },
  };
}

/** Sends a drag's latest value once a frame. `flush` sends what waits now, so that nothing of the
 *  drag comes after the step is sealed. */
export function perFrame<T>(send: (v: T) => void, frame: (f: () => void) => unknown = requestAnimationFrame) {
  let waiting: { v: T } | null = null;
  let asked = false;
  const flush = () => {
    const w = waiting;
    waiting = null;
    if (w) send(w.v);
  };
  return {
    push(v: T) {
      waiting = { v };
      if (asked) return;
      asked = true;
      frame(() => {
        asked = false;
        flush();
      });
    },
    flush,
  };
}

export const editor = {
  open: (projectDir: string) => call<EditorState>('open', { project_dir: projectDir }),
  state: () => call<EditorState>('state'),
  edit: (op: EditOp, coalesce?: string) => call<DocUpdate>('edit', { op: wholeNs(op), coalesce: coalesce ?? null }),
  versions: () => call<Version[]>('versions'),
  restoreVersion: (name: string) => call<DocUpdate>('restore_version', { name }),
  undo: () => call<DocUpdate>('undo'),
  redo: () => call<DocUpdate>('redo'),
  zoomToClicks: () => call<DocUpdate>('zoom_to_clicks'),
  seal: () => call<DocUpdate>('seal'),
  copy: (range: Selection) => call<DocUpdate>('copy', { range }),
  cut: (range: Selection) => call<DocUpdate>('cut', { range }),
  paste: (at: number) => call<DocUpdate>('paste', { at_tl_ns: Math.round(at) }),
  play: (from?: number) => call<{ playhead_tl_ns: number; playing: boolean }>('play', { from_tl_ns: from == null ? null : Math.round(from) }),
  pause: () => call<{ playhead_tl_ns: number; playing: boolean }>('pause'),
  seek: (t: number) => call<void>('seek', { tl_ns: Math.round(t) }),
  rect: (rect: { x: number; y: number; w: number; h: number } | null) => call<void>('rect', { rect }),
  backgroundImage: (path: string) => call<Background>('background_image', { path }),
  fonts: () => call<{ bundled: import('./text.ts').FontInfo[]; system: string[] }>('fonts'),
  pickColor: () => call<[number, number, number, number] | null>('pick_color'),
  sensitiveFind: () => call<Suggestion[] | null>('sensitive_find'),
  takeOffer: () => call<void>('take_offer'),
  dropOffer: () => call<void>('drop_offer'),
  sensitiveStop: () => call<void>('sensitive_stop'),
  exportOptions: () => call<unknown>('export_options'),
  exportEstimate: (settings: unknown, range: [number, number] | null) => call<unknown>('export_estimate', { settings, range }),
  exportStart: (settings: unknown, range: [number, number] | null) => call<string>('export_start', { settings, range }),
  exportFrame: (tl_ns: number) => call<string>('export_frame', { tl_ns }),
  exportPresetSave: (name: string, settings: unknown) => call<unknown>('export_preset_save', { name, settings }),
  exportPresetDelete: (name: string) => call<unknown>('export_preset_delete', { name }),
  chooseFolder: () => call<string | null>('choose_folder'),
  copyFile: (path: string) => call<void>('copy_file', { path }),
  openFile: (path: string) => call<void>('open_file', { path }),
  rename: (title: string) => call<string>('rename', { title }),
  soundFix: (even_loudness: boolean, less_noise: boolean) => call<DocUpdate>('sound_fix', { even_loudness, less_noise }),
  silences: (thresholdDb: number | null, minMs: number) =>
    call<Silences>('silences', { threshold_db: thresholdDb, min_ms: minMs }),
  /** Starts the camera and microphone for a take at the playhead; resolves once they record. */
  takeStart: (camera: string | null, mic: string | null) => call<{ at_tl_ns: number }>('take_start', { camera, mic }),
  voiceStart: (mic: string | null) => call<{ at_tl_ns: number }>('take_voice', { mic }),
  /** Plays the timeline from the take's start; `sound` plays it aloud (headphones). */
  takeRoll: (sound: boolean) => call<void>('take_roll', { sound }),
  takeStop: () => call<EditorState>('take_stop'),
  takeCancel: () => call<void>('take_cancel'),
  takeAdd: () => call<EditorState>('take_add'),
  takeDelete: () => call<EditorState>('take_delete'),
  /** These three resolve to `null` when the person cancels; what was added comes as `editor-add`. */
  addPicture: () => call<unknown>('add_picture'),
  addVideo: () => call<unknown>('add_video'),
  addMusic: () => call<unknown>('add_music'),
  addSticker: (id: string) => call<unknown>('add_sticker', { id }),
  addEffect: (id: string) => call<unknown>('add_effect', { id }),
  addCancel: () => call<void>('add_cancel'),
  stickers: () => call<StickerGroup[]>('stickers'),
  /** A picture the person chooses, copied into the project for an edit to name. */
  addAsset: () => call<{ file: string } | null>('add_asset'),
  addRecording: (dir: string, part: JoinPart, at_tl_ns: number) => call<unknown>('add_recording', { project_dir: dir, part, at_tl_ns: Math.round(at_tl_ns) }),
};

export interface Sticker { id: string; name: string; words: string }
export interface StickerGroup { group: string; items: Sticker[] }

/** Those with every word of `text` in their name or the words to find them by. */
export function findStickers(groups: StickerGroup[], text: string): StickerGroup[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return groups;
  const hits = (s: Sticker) => words.every((w) => `${s.name} ${s.words}`.toLowerCase().includes(w));
  return groups.map((g) => ({ ...g, items: g.items.filter(hits) })).filter((g) => g.items.length > 0);
}

export type JoinPart = 'all' | 'screen' | 'camera' | 'sound';

export interface Adding {
  /** `stopped`: it failed or was canceled, and whoever asked has been told. */
  state: 'adding' | 'added' | 'failed' | 'stopped';
  name?: string;
  /** How much of a video has been read, 0 to 1. */
  fraction?: number;
  error?: string;
  item?: { picture?: string; sound?: string; recording?: string };
}

export function keptTakeText(t: KeptTake): string {
  const long = t.duration_ns ? ` (${formatTime(t.duration_ns)} long)` : '';
  return `A ${t.voice ? 'voice-over' : 'camera take'} recorded at ${formatTime(t.at_tl_ns)}${long} is not on the timeline yet.`;
}

export const soundRate = (s: Sound): number => (s.speed ? s.speed.num / s.speed.den : 1);
export const soundLen = (s: Sound): number => {
  const len = s.src_out_ns - s.src_in_ns;
  return s.speed ? Math.floor((len * s.speed.den) / s.speed.num) : len;
};

export function dragSound(it: Sound, fileLen: number, s: number, e: number): Sound {
  const end = it.start_tl_ns + soundLen(it);
  const rate = soundRate(it);
  if (s !== it.start_tl_ns && e === end) {
    const by = Math.max(s - it.start_tl_ns, -it.src_in_ns / rate, -it.start_tl_ns);
    return { ...it, start_tl_ns: Math.round(it.start_tl_ns + by), src_in_ns: Math.max(0, Math.round(it.src_in_ns + by * rate)) };
  }
  if (s === it.start_tl_ns) return { ...it, src_out_ns: Math.min(Math.round(it.src_out_ns + (e - end) * rate), fileLen) };
  return { ...it, start_tl_ns: Math.max(0, s) };
}

const laidOver = (t: EditorTrack): boolean => t.kind === 'voice_over' || t.kind === 'music';

/** Whether it is the sound of a video laid over this one. */
export const filmSound = (doc: Pick<Doc, 'pictures'>, id: string): boolean => (doc.pictures ?? []).some((p) => p.film?.sound_id === id);

export function soundTracks(tracks: EditorTrack[], doc: Pick<Doc, 'sounds' | 'pictures'>): EditorTrack[] {
  return tracks.filter((t) => laidOver(t) && ((doc.sounds ?? []).some((s) => s.track_id === t.id) || filmSound(doc, t.id)));
}

export const isMusic = (tracks: EditorTrack[], s: Sound): boolean => tracks.some((t) => t.id === s.track_id && t.kind === 'music');

export function soundKind(tracks: EditorTrack[], s: Sound): 'voice' | 'music' | 'effect' {
  const t = tracks.find((x) => x.id === s.track_id);
  return t?.effect ? 'effect' : t?.kind === 'music' ? 'music' : 'voice';
}

export function soundName(tracks: EditorTrack[], id: string): string {
  const t = tracks.find((x) => x.id === id);
  if (t?.name) return t.name;
  if (t?.kind === 'music') return 'Music';
  const all = tracks.filter((x) => x.kind === 'voice_over' && !x.name);
  return all.length > 1 ? `Voice-over ${all.findIndex((x) => x.id === id) + 1}` : 'Voice-over';
}

/** The recording joined to this one that plays at `rec`, and where it starts there. */
export function joinedAt(joined: { start_rec_ns: number; title: string }[], rec: number): { start_rec_ns: number; title: string } | null {
  return [...joined].reverse().find((j) => j.start_rec_ns <= rec) ?? null;
}

/** The camera tracks of the takes recorded in the editor, in the order they were added. */
export function takeIds(tracks: EditorTrack[]): string[] {
  return tracks.filter((t) => t.kind === 'camera' && t.take === t.id).map((t) => t.id);
}

/** "Take 1", "Take 2", … by the order the takes were added. */
export function takeLabel(tracks: EditorTrack[], take: string): string {
  const i = takeIds(tracks).indexOf(take);
  return i < 0 ? 'Take' : `Take ${i + 1}`;
}

/** A track's name in the Audio list: a take's microphone says which take. */
export function trackLabel(t: EditorTrack, tracks: EditorTrack[]): string {
  if (laidOver(t)) return soundName(tracks, t.id);
  return t.take ? `${takeLabel(tracks, t.take)} ${trackName(t.kind).toLowerCase()}` : trackName(t.kind);
}

/** The overlay of the recording's own camera: the first that is not a take's. */
export function mainOverlay(doc: Doc, tracks: EditorTrack[]): CameraOverlay | null {
  const takes = new Set(takeIds(tracks));
  return doc.camera_layout.overlays.find((o) => !takes.has(o.track_id)) ?? null;
}

/** The overlay placing the camera shown at `tl`: the renderer's word for it when known, else
 *  the overlay of the camera clip there, else the recording's own camera's. */
export function overlayAt(doc: Doc, tracks: EditorTrack[], tl: number, shown?: string | null): CameraOverlay | null {
  const overlays = doc.camera_layout.overlays;
  if (shown) {
    const o = overlays.find((x) => x.id === shown);
    if (o) return o;
  }
  const cam = doc.camera_edl?.clips;
  if (cam) {
    const at = locate(cam, starts(cam), tl);
    const src = at && !cam[at.index].hidden ? cam[at.index].source : null;
    if (src) return overlays.find((o) => o.track_id === src) ?? null;
  }
  return mainOverlay(doc, tracks);
}

export interface Silences {
  ranges: [number, number][];
  removed_ns: number;
  duration_ns: number;
  threshold_db: number;
  suggested_db: number;
}

export const SPEEDS: { speed: Speed; label: string }[] = [
  { speed: { num: 1, den: 2 }, label: '0.5×' },
  { speed: { num: 1, den: 1 }, label: '1×' },
  { speed: { num: 3, den: 2 }, label: '1.5×' },
  { speed: { num: 2, den: 1 }, label: '2×' },
  { speed: { num: 4, den: 1 }, label: '4×' },
];

export const sameSpeed = (a: Speed, b: Speed): boolean => a.num * b.den === b.num * a.den;
export const speedLabel = (s: Speed): string =>
  SPEEDS.find((x) => sameSpeed(x.speed, s))?.label ?? `${(s.num / s.den).toFixed(2)}×`;

const HOLD_SRC_NS = 10_000;
export const HOLD_DEFAULT_NS = 2 * NS;
export const HOLD_MIN_NS = 100_000_000;
export const HOLD_MAX_NS = 600 * NS;

export const isHold = (c: Clip): boolean =>
  !c.hidden && c.src_out_rec_ns - c.src_in_rec_ns === HOLD_SRC_NS && c.speed.num === 1 && c.speed.den > 1;

export function spanClip(clips: Clip[], index: number, rec: number): Stretch {
  const c = clips[index];
  if (!isHold(c)) return c;
  const around = [...clips.slice(index + 1), ...clips.slice(0, index).reverse()];
  return (
    around.find((x) => !x.hidden && !x.source && !isHold(x) && x.src_in_rec_ns <= rec && rec < x.src_out_rec_ns) ?? {
      src_in_rec_ns: Math.max(0, rec - 3 * NS),
      src_out_rec_ns: rec + 3 * NS,
    }
  );
}

export function tlLen(c: Clip): number {
  return Math.floor(((c.src_out_rec_ns - c.src_in_rec_ns) * c.speed.den) / c.speed.num);
}

/** How much of its source `c` has played `off` into it (Rust `Clip::played`). */
function played(c: Clip, off: number): number {
  const len = c.src_out_rec_ns - c.src_in_rec_ns;
  const done = c.ramp ? Math.trunc(len * rampDone(c.ramp, off / Math.max(tlLen(c), 1))) : Math.floor((off * c.speed.num) / c.speed.den);
  return Math.min(done, len);
}

/** Where the source on the other side of a cut `off` into the clip begins. */
const clipEdge = (c: Clip, off: number): number => (c.reversed ? Math.max(c.src_out_rec_ns - played(c, off), c.src_in_rec_ns) : c.src_in_rec_ns + played(c, off));

/** The recording time shown `off` into the clip. */
export const clipRec = (c: Clip, off: number): number => (c.reversed ? Math.max(clipEdge(c, off) - 1, c.src_in_rec_ns) : clipEdge(c, off));

/** How far into the clip the recording time `rec` plays. */
export function clipTl(c: Clip, rec: number): number {
  const len = c.src_out_rec_ns - c.src_in_rec_ns;
  const done = Math.min(Math.max(c.reversed ? c.src_out_rec_ns - rec : rec - c.src_in_rec_ns, 0), len);
  return c.ramp ? Math.trunc(tlLen(c) * rampTime(c.ramp, done / Math.max(len, 1))) : Math.floor((done * c.speed.den) / c.speed.num);
}

/** What the source times at a clip's edge become when it is dragged by `by` on the timeline. */
export function trimmedTo(c: Clip, edge: 'start' | 'end', by: number): { rec_ns: number; tl_len: number } {
  const step = (by * c.speed.num) / c.speed.den;
  const least = 10_000_000;
  const rec =
    (edge === 'start') === !c.reversed
      ? Math.min(Math.max(c.src_in_rec_ns + (c.reversed ? -step : step), 0), c.src_out_rec_ns - least)
      : Math.max(c.src_out_rec_ns + (c.reversed ? -step : step), c.src_in_rec_ns + least);
  const len = (edge === 'start') === !c.reversed ? c.src_out_rec_ns - rec : rec - c.src_in_rec_ns;
  return { rec_ns: Math.round(rec), tl_len: (len * c.speed.den) / c.speed.num };
}

export function starts(clips: Clip[]): number[] {
  const out = [0];
  let t = 0;
  for (const c of clips) {
    t += tlLen(c);
    out.push(t);
  }
  return out;
}

interface Located { index: number; start: number; end: number; rec_ns: number }

export function locate(clips: Clip[], st: number[], tl: number): Located | null {
  const total = st[st.length - 1] ?? 0;
  if (tl < 0 || tl >= total || clips.length === 0) return null;
  let lo = 0;
  let hi = clips.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (st[mid] <= tl) lo = mid;
    else hi = mid - 1;
  }
  const c = clips[lo];
  return { index: lo, start: st[lo], end: st[lo + 1], rec_ns: clipRec(c, tl - st[lo]) };
}

/** Timeline positions where a recording time is shown (one per clip that contains it). */
export function recToTl(clips: Clip[], st: number[], rec: number): number[] {
  const out: number[] = [];
  clips.forEach((c, i) => {
    const held = i > 0 && isHold(clips[i - 1]) && clips[i - 1].src_in_rec_ns === rec && c.src_in_rec_ns === rec;
    if (!held && rec >= c.src_in_rec_ns && rec < c.src_out_rec_ns) {
      out.push(st[i] + clipTl(c, rec));
    }
  });
  return out;
}

/** The marker time before (`dir` −1) or after (+1) `t`, more than `eps` away; null when none. */
export function markerJump(markers: TimelineMarker[], t: number, dir: 1 | -1, eps: number): number | null {
  const times = markers.map((m) => m.tl_ns);
  const next = dir > 0 ? times.find((m) => m > t + eps) : [...times].reverse().find((m) => m < t - eps);
  return next ?? null;
}

export function keyAt(keys: CameraKey[], rec: number): CameraKey | null {
  if (keys.length === 0) return null;
  let k = keys[0];
  for (const x of keys) if (x.t_rec_ns <= rec) k = x;
  return k;
}

export function snapTo(t: number, targets: number[], thresholdNs: number): number {
  let best = t;
  let dist = thresholdNs;
  for (const x of targets) {
    const d = Math.abs(x - t);
    if (d <= dist) {
      dist = d;
      best = x;
    }
  }
  return best;
}

/** `m:ss.t` (tenths), or `m:ss:ff` (frames) when `fps` is given; hours when needed. */
export function formatTime(ns: number, fps = 0): string {
  const neg = ns < 0;
  const t = Math.abs(ns) / NS;
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = Math.floor(t % 60);
  const frac = fps > 0 ? String(Math.floor((t % 1) * fps)).padStart(2, '0') : String(Math.floor((t % 1) * 10));
  const sep = fps > 0 ? ':' : '.';
  const body = h ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}` : `${m}:${String(s).padStart(2, '0')}`;
  return `${neg ? '−' : ''}${body}${sep}${frac}`;
}

/** Ruler tick spacing (ns) for a zoom, so labels stay at least `minPx` apart. */
export function tickStep(pxPerSec: number, minPx = 70): number {
  const steps = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
  for (const s of steps) if (s * pxPerSec >= minPx) return s * NS;
  return 3600 * NS;
}

export function trackName(kind: EditorTrack['kind']): string {
  return { screen: 'Screen', camera: 'Camera', mic: 'Microphone', system_audio: 'System audio', device_audio: 'Device sound', voice_over: 'Voice-over', music: 'Music' }[kind];
}

/** Rows for timeline items: each goes on the first row that is free at its start, so items that
 * overlap in time stack and the rest share row 0. */
export function stackRows(items: { id: string; start_tl_ns: number; end_tl_ns: number }[]): { rows: number; row: Map<string, number> } {
  const sorted = [...items].sort((a, b) => a.start_tl_ns - b.start_tl_ns || a.end_tl_ns - b.end_tl_ns);
  const ends: number[] = [];
  const row = new Map<string, number>();
  for (const it of sorted) {
    let r = ends.findIndex((e) => e <= it.start_tl_ns);
    if (r < 0) r = ends.push(0) - 1;
    ends[r] = it.end_tl_ns;
    row.set(it.id, r);
  }
  return { rows: Math.max(1, ends.length), row };
}
