// Pictures laid over the video (mirrors sc_core::pictures, ADR-121).

import type { Speed } from './editor.ts';
import { croppedSize, type Crop, type Cutout, type Look } from './effects.ts';
import type { Size } from './geometry.ts';
import { keysFrom, spotAt, spotted, type MotionKey, type Spot } from './motion.ts';
import type { PointF } from './types.ts';

/** What a video over the video plays (sc_core::films, ADR-129). */
export interface Film {
  track_id: string;
  sound_id?: string | null;
  /** Where it starts, in the time of its own file. */
  src_in_ns: number;
  speed: Speed;
}

export interface Picture {
  id: string;
  file: string;
  px: Size;
  start_tl_ns: number;
  end_tl_ns: number;
  layer: number;
  center_norm: PointF;
  /** Its longer side, as a share of the video's shorter one. */
  size_norm: number;
  rotation_deg: number;
  opacity: number;
  corner_radius: number;
  fade_ns: number;
  /** A video instead; `file` is then a picture of its start. */
  film?: Film | null;
  crop?: Crop | null;
  /** Only for a video, like `cutout`. */
  look?: Look | null;
  cutout?: Cutout | null;
  motion?: MotionKey[];
  /** The sticker or emoji it was made from. */
  sticker?: string;
}

export const PICTURE_SIZE = { min: 0.02, max: 6 } as const;
export const PICTURE_FADE_NS = 300_000_000;
const MARGIN = 0.04;

export function pictureSize(p: Pick<Picture, 'px' | 'size_norm' | 'crop'>, canvas: Size): Size {
  const px = croppedSize(p.crop, p.px);
  const k = (p.size_norm * Math.min(canvas.w, canvas.h)) / Math.max(px.w, px.h, 1);
  return { w: px.w * k, h: px.h * k };
}

const ownSpot = (p: Picture): Spot => ({ center_norm: p.center_norm, size: p.size_norm, rotation_deg: p.rotation_deg, opacity: p.opacity });

/** Where a picture is at `tl` on the timeline. */
export const pictureSpot = (p: Picture, tl: number): Spot => spotAt(ownSpot(p), p.motion, tl - p.start_tl_ns);

export function pictureAt(p: Picture, tl: number, patch: Partial<Spot>): Picture {
  const { own, motion } = spotted(ownSpot(p), p.motion, tl - p.start_tl_ns, { ...pictureSpot(p, tl), ...patch });
  return { ...p, center_norm: own.center_norm, size_norm: own.size, rotation_deg: own.rotation_deg, opacity: own.opacity, motion };
}

export const pictureLabel = (p: Picture): string => (p.film ? 'Video' : p.sticker ? (/^[a-z-]+$/.test(p.sticker) ? 'Sticker' : p.sticker) : 'Picture');

/** `p` moved or trimmed to `s..e` on the timeline. What a trimmed start leaves plays and moves on
 *  as it did. */
export function dragPicture(p: Picture, s: number, e: number): Picture {
  if (s === p.start_tl_ns || e !== p.end_tl_ns) return { ...p, start_tl_ns: s, end_tl_ns: e };
  let start = s;
  let film = p.film;
  if (film) {
    const rate = film.speed.num / film.speed.den;
    start = Math.max(s, p.start_tl_ns - Math.floor(film.src_in_ns / rate));
    film = { ...film, src_in_ns: Math.max(0, Math.round(film.src_in_ns + (start - p.start_tl_ns) * rate)) };
  }
  return { ...p, start_tl_ns: start, film, motion: keysFrom(p.motion ?? [], start - p.start_tl_ns) };
}

/** The same part of its file at another speed: it shows for longer or shorter, and its moves with it. */
export function respeedFilm(p: Picture, speed: Speed): Picture {
  if (!p.film) return p;
  const k = (p.film.speed.num / p.film.speed.den) * (speed.den / speed.num);
  const len = Math.max(Math.round((p.end_tl_ns - p.start_tl_ns) * k), 100_000_000);
  return { ...p, end_tl_ns: p.start_tl_ns + len, film: { ...p.film, speed }, motion: (p.motion ?? []).map((m) => ({ ...m, at_ns: Math.round(m.at_ns * k) })) };
}

/** Moved by `dx, dy` (fractions of the frame), and every place it moves to with it. */
export function shifted<T extends Pick<Picture, 'center_norm' | 'motion'>>(p: T, dx: number, dy: number): T {
  const by = (c: PointF) => ({ x: c.x + dx, y: c.y + dy });
  return { ...p, center_norm: by(p.center_norm), motion: (p.motion ?? []).map((m) => ({ ...m, center_norm: by(m.center_norm) })) };
}

export const PLACES = [
  { label: 'Top left', sign: '↖', x: -1, y: -1 },
  { label: 'Top right', sign: '↗', x: 1, y: -1 },
  { label: 'Middle', sign: '•', x: 0, y: 0 },
  { label: 'Bottom left', sign: '↙', x: -1, y: 1 },
  { label: 'Bottom right', sign: '↘', x: 1, y: 1 },
] as const;

/** Its middle when it lies in a corner of the canvas, or in the middle. */
export function placed(p: Pick<Picture, 'px' | 'size_norm' | 'crop'>, canvas: Size, at: { x: -1 | 0 | 1; y: -1 | 0 | 1 }): PointF {
  const s = pictureSize(p, canvas);
  const m = MARGIN * Math.min(canvas.w, canvas.h);
  const along = (side: -1 | 0 | 1, len: number, of: number) => (side === 0 ? 0.5 : side < 0 ? (m + len / 2) / of : 1 - (m + len / 2) / of);
  return { x: along(at.x, s.w, canvas.w), y: along(at.y, s.h, canvas.h) };
}

export function newLayer(items: { layer: number }[], dir: 1 | -1): number {
  const layers = items.map((i) => i.layer);
  if (!layers.length) return 0;
  return dir > 0 ? Math.max(...layers) + 1 : Math.min(...layers) - 1;
}
