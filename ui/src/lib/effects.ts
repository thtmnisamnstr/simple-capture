// What a clip does besides playing (mirrors sc_core::{effects, look, cutout, ramp}): crop and turn,
// a look, a cut-out background, a changing speed. ui/tests/effects_math.json, which the engine
// writes, holds the sums here to the engine's.

import lists from './effects.json' with { type: 'json' };
import type { Size } from './geometry.ts';
import type { Rgba } from './types.ts';

export interface Named { id: string; name: string }
export const FILTERS: Named[] = lists.filters;
export const VOICES: Named[] = lists.voices;
export const SOUND_EFFECTS: Named[] = lists.sounds;
export const RAMPS: (Named & Ramp)[] = lists.ramps;
export const nameIn = (list: Named[], id: string | null | undefined): string | null => list.find((x) => x.id === id)?.name ?? null;

export interface RampPoint { at: number; speed: number }
export interface Ramp { points: RampPoint[] }
export const RAMP = { min: 0.1, max: 10, most: 12, gap: 0.01 } as const;

const area = (a: RampPoint, b: RampPoint) => ((a.speed + b.speed) / 2) * (b.at - a.at);

export function rampMean(r: Ramp): number {
  let sum = 0;
  for (let i = 1; i < r.points.length; i++) sum += area(r.points[i - 1], r.points[i]);
  return sum;
}

/** The share of the source played at `u` (0 to 1) of the clip's time. */
export function rampDone(r: Ramp, u: number): number {
  if (u >= 1) return 1;
  const at = Math.max(u, 0);
  let sum = 0;
  for (let i = 1; i < r.points.length; i++) {
    const [a, b] = [r.points[i - 1], r.points[i]];
    if (at < b.at) {
      const x = at - a.at;
      return (sum + x * (a.speed + (((b.speed - a.speed) / (b.at - a.at)) * x) / 2)) / rampMean(r);
    }
    sum += area(a, b);
  }
  return 1;
}

/** The other way round: when the share `s` of the source has played. */
export function rampTime(r: Ramp, s: number): number {
  if (s >= 1) return 1;
  let left = Math.max(s, 0) * rampMean(r);
  for (let i = 1; i < r.points.length; i++) {
    const [a, b] = [r.points[i - 1], r.points[i]];
    const here = area(a, b);
    if (left < here) {
      const slope = (b.speed - a.speed) / (b.at - a.at);
      return a.at + (2 * left) / (a.speed + Math.sqrt(Math.max(a.speed * a.speed + 2 * slope * left, 0)));
    }
    left -= here;
  }
  return 1;
}

export const sameRamp = (a: Ramp | null | undefined, b: Ramp | null | undefined): boolean =>
  !!a && !!b && a.points.length === b.points.length && a.points.every((p, i) => Math.abs(p.at - b.points[i].at) < 1e-3 && Math.abs(p.speed - b.points[i].speed) < 1e-3);

/** `r` with the point `i` at `at` and `speed`, between its neighbours; the first and the last stay
 *  at the ends. */
export function movePoint(r: Ramp, i: number, at: number, speed: number): Ramp {
  const p = r.points;
  const last = p.length - 1;
  const x = i === 0 ? 0 : i === last ? 1 : Math.min(Math.max(at, p[i - 1].at + RAMP.gap * 2), p[i + 1].at - RAMP.gap * 2);
  const v = Math.min(Math.max(speed, RAMP.min), RAMP.max);
  return { ...r, points: p.map((q, k) => (k === i ? { ...q, at: x, speed: Math.round(v * 100) / 100 } : q)) };
}

export function addPoint(r: Ramp, at: number, speed: number): { ramp: Ramp; index: number } | null {
  const index = r.points.findIndex((p) => p.at > at);
  if (index < 1 || r.points.length >= RAMP.most) return null;
  if (at - r.points[index - 1].at < RAMP.gap * 2 || r.points[index].at - at < RAMP.gap * 2) return null;
  const points = [...r.points.slice(0, index), { at, speed }, ...r.points.slice(index)];
  return { ramp: movePoint({ ...r, points }, index, at, speed), index };
}

export function removePoint(r: Ramp, i: number): Ramp {
  return i <= 0 || i >= r.points.length - 1 ? r : { ...r, points: r.points.filter((_, k) => k !== i) };
}

export interface Rect { x: number; y: number; w: number; h: number }
export interface Crop {
  rect_norm: Rect;
  /** Clockwise. */
  quarter_turns: number;
  flip: boolean;
  /** Clockwise. */
  angle_deg: number;
}
export const CROP = { least: 0.05, angle: 45 } as const;
export const WHOLE: Rect = { x: 0, y: 0, w: 1, h: 1 };
export const cropOf = (c: Crop | null | undefined): Crop => ({ rect_norm: { ...WHOLE }, quarter_turns: 0, flip: false, angle_deg: 0, ...c });

export function cropChanges(c: Crop | null | undefined): boolean {
  if (!c) return false;
  const r = c.rect_norm;
  return c.quarter_turns % 4 !== 0 || c.flip || c.angle_deg !== 0 || r.x > 0 || r.y > 0 || r.w < 1 || r.h < 1;
}

export const turnedSize = (c: Pick<Crop, 'quarter_turns'>, s: Size): Size => (c.quarter_turns % 2 ? { w: s.h, h: s.w } : s);

/** The part of the turned picture that shows: `rect_norm`, or as much of it as leaves no empty
 *  corner once the picture is straightened (Rust `Crop::fitted`). */
export function fitted(c: Crop, size: Size): Rect {
  const r = c.rect_norm;
  if (c.angle_deg === 0) return r;
  const { w, h } = turnedSize(c, size);
  const rad = (c.angle_deg * Math.PI) / 180;
  const [sin, cos] = [Math.sin(rad), Math.cos(rad)];
  const back = (x: number, y: number) => [cos * x + sin * y, -sin * x + cos * y];
  const mid = back((r.x + r.w / 2 - 0.5) * w, (r.y + r.h / 2 - 0.5) * h);
  const half = [(r.w * w) / 2, (r.h * h) / 2];
  const reach = [back(half[0], half[1]), back(half[0], -half[1])];
  const most = (at: number, side: number, axis: 0 | 1) => Math.max((side / 2 - Math.abs(at)) / Math.max(Math.abs(reach[0][axis]), Math.abs(reach[1][axis]), 1e-9), 0);
  const k = Math.min(most(mid[0], w, 0), most(mid[1], h, 1), 1);
  if (k < CROP.least / Math.min(r.w, r.h)) {
    const middle = { x: 0.5 - r.w / 2, y: 0.5 - r.h / 2, w: r.w, h: r.h };
    if (middle.x !== r.x || middle.y !== r.y) return fitted({ ...c, rect_norm: middle }, size);
  }
  return { x: r.x + (r.w * (1 - k)) / 2, y: r.y + (r.h * (1 - k)) / 2, w: r.w * k, h: r.h * k };
}

/** How large the part of a picture of `size` that shows is (Rust `Crop::size_on`). */
export function croppedSize(c: Crop | null | undefined, size: Size): Size {
  if (!c) return size;
  const r = fitted(c, size);
  const t = turnedSize(c, size);
  const side = (n: number, k: number) => Math.min(Math.max(Math.round(n * k), 1), Math.max(n, 1));
  return { w: side(t.w, r.w), h: side(t.h, r.h) };
}

/** `c` turned a quarter clockwise as it is seen, still showing the same part. The picture is
 *  mirrored after it is turned, which makes a turn go the other way. */
export function turnedOnce(c: Crop): Crop {
  const r = c.rect_norm;
  return { ...c, quarter_turns: (c.quarter_turns + (c.flip ? 3 : 1)) % 4, rect_norm: { x: 1 - r.y - r.h, y: r.x, w: r.h, h: r.w } };
}

/** `c` mirrored as it is seen, still showing the same part. */
export function flipped(c: Crop): Crop {
  const r = c.rect_norm;
  return { ...c, flip: !c.flip, angle_deg: -c.angle_deg, rect_norm: { ...r, x: 1 - r.x - r.w } };
}

/** The largest rectangle of the shape `ratio` (width by height, in pixels) inside `r`. */
export function shapedRect(r: Rect, ratio: number, size: Size): Rect {
  const k = (ratio * size.h) / size.w;
  const w = Math.min(r.w, r.h * k);
  const h = w / k;
  const at = (from: number, len: number, side: number) => Math.min(Math.max(from + (len - side) / 2, 0), 1 - side);
  return { x: at(r.x, r.w, w), y: at(r.y, r.h, h), w, h };
}

/** `r` dragged by `dx, dy`, whole or by a corner or an edge (`0` for an axis that stays); with a
 *  `ratio` it keeps that shape. */
export function dragCrop(r: Rect, dx: number, dy: number, part: [number, number] | null, ratio: number | null, size: Size): Rect {
  if (!part) return { ...r, x: Math.min(Math.max(r.x + dx, 0), 1 - r.w), y: Math.min(Math.max(r.y + dy, 0), 1 - r.h) };
  const side = (from: number, len: number, by: number, dir: number): [number, number] => {
    if (dir === 0) return [from, len];
    if (dir < 0) {
      const to = from + len;
      const at = Math.min(Math.max(from + by, 0), to - CROP.least);
      return [at, to - at];
    }
    return [from, Math.min(Math.max(len + by, CROP.least), 1 - from)];
  };
  const [x, w] = side(r.x, r.w, dx, part[0]);
  const [y, h] = side(r.y, r.h, dy, part[1]);
  if (ratio === null) return { x, y, w, h };
  const k = (ratio * size.h) / size.w;
  const fixed = { x: part[0] < 0 ? r.x + r.w : r.x, y: part[1] < 0 ? r.y + r.h : r.y };
  const room = { w: part[0] < 0 ? fixed.x : 1 - fixed.x, h: part[1] < 0 ? fixed.y : 1 - fixed.y };
  const want = part[0] === 0 ? h * k : part[1] === 0 ? w : Math.max(w, h * k);
  const nw = Math.min(Math.max(want, CROP.least, CROP.least * k), room.w, room.h * k);
  const nh = nw / k;
  return { x: part[0] < 0 ? fixed.x - nw : fixed.x, y: part[1] < 0 ? fixed.y - nh : fixed.y, w: nw, h: nh };
}

export interface Look {
  filter?: string | null;
  strength: number;
  brightness: number;
  contrast: number;
  saturation: number;
  warmth: number;
  tint: number;
  highlights: number;
  shadows: number;
  fade: number;
  vignette: number;
}
export type Adjustment = Exclude<keyof Look, 'filter' | 'strength'>;
/** Each with the least it goes to; the most is 1. */
export const ADJUSTMENTS: [Adjustment, string, -1 | 0][] = [
  ['brightness', 'Brightness', -1],
  ['contrast', 'Contrast', -1],
  ['saturation', 'Colour', -1],
  ['warmth', 'Warmth', -1],
  ['tint', 'Tint', -1],
  ['highlights', 'Highlights', -1],
  ['shadows', 'Shadows', -1],
  ['fade', 'Fade', 0],
  ['vignette', 'Dark edges', 0],
];
export const lookOf = (l: Look | null | undefined): Look => ({
  filter: null, strength: 1, brightness: 0, contrast: 0, saturation: 0, warmth: 0, tint: 0, highlights: 0, shadows: 0, fade: 0, vignette: 0, ...l,
});
/** `null` once nothing is changed. */
export function lookWith(l: Look | null | undefined, patch: Partial<Look>): Look | null {
  const next = { ...lookOf(l), ...patch };
  return next.filter || ADJUSTMENTS.some(([k]) => next[k] !== 0) ? next : null;
}
export function lookName(l: Look | null | undefined): string {
  if (!l) return 'As recorded';
  const adjusted = ADJUSTMENTS.some(([k]) => l[k] !== 0);
  const filter = l.filter ? (nameIn(FILTERS, l.filter) ?? 'From a newer version') : null;
  return filter ? (adjusted ? `${filter}, adjusted` : filter) : 'Adjusted';
}

export type Behind = { kind: 'nothing' } | { kind: 'blur'; amount: number } | { kind: 'color'; color: Rgba } | { kind: 'picture'; file: string };
export interface Cutout {
  by: 'person' | 'color' | (string & {});
  color: Rgba;
  reach: number;
  soft: number;
  behind: Behind;
}
export const WALL: Rgba = [0, 0.69, 0.25, 1];
export const newCutout = (by: 'person' | 'color', behind: Behind = { kind: 'nothing' }): Cutout => ({ by, color: [...WALL], reach: 0.25, soft: 0.15, behind });

export function cutoutName(c: Cutout | null | undefined): string {
  if (!c) return 'As recorded';
  return { nothing: 'Removed', blur: 'Blurred', color: 'A colour', picture: 'A picture' }[c.behind.kind] ?? 'From a newer version';
}
