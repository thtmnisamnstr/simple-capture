// Pictures laid over the video (mirrors sc_core::pictures, ADR-121).

import type { Size } from './geometry.ts';
import type { PointF } from './types.ts';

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
}

export const PICTURE_SIZE = { min: 0.02, max: 6 } as const;
export const PICTURE_FADE_NS = 300_000_000;
const MARGIN = 0.04;

export function pictureSize(p: Pick<Picture, 'px' | 'size_norm'>, canvas: Size): Size {
  const k = (p.size_norm * Math.min(canvas.w, canvas.h)) / Math.max(p.px.w, p.px.h, 1);
  return { w: p.px.w * k, h: p.px.h * k };
}

export const PLACES = [
  { label: 'Top left', sign: '↖', x: -1, y: -1 },
  { label: 'Top right', sign: '↗', x: 1, y: -1 },
  { label: 'Middle', sign: '•', x: 0, y: 0 },
  { label: 'Bottom left', sign: '↙', x: -1, y: 1 },
  { label: 'Bottom right', sign: '↘', x: 1, y: 1 },
] as const;

/** Its middle when it lies in a corner of the canvas, or in the middle. */
export function placed(p: Pick<Picture, 'px' | 'size_norm'>, canvas: Size, at: { x: -1 | 0 | 1; y: -1 | 0 | 1 }): PointF {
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
