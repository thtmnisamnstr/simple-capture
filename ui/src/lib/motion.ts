// An item that moves while it shows (mirrors sc_core::motion, ADR-130).

import type { PointF } from './types.ts';

export type KeyEasing = 'step' | 'linear' | 'ease_in_out';
export interface MotionKey {
  /** From the item's start. */
  at_ns: number;
  center_norm: PointF;
  /** Times the item's own size. */
  scale: number;
  /** Added to the item's own turn. */
  rotation_deg: number;
  /** Times the item's own opacity. */
  opacity: number;
  /** How it goes on from here to the next key. */
  easing: KeyEasing;
}
export type Pose = Omit<MotionKey, 'at_ns' | 'easing'>;

export const MOTION_SCALE = { min: 0.05, max: 10 } as const;
export const MOTION_KEYS_MAX = 100;
export const MOTION_GAP_NS = 20_000_000;
export const KEY_EASINGS: [KeyEasing, string][] = [
  ['ease_in_out', 'Smooth'],
  ['linear', 'Even'],
  ['step', 'Jump'],
];

const poseOf = ({ center_norm, scale, rotation_deg, opacity }: MotionKey): Pose => ({ center_norm: { ...center_norm }, scale, rotation_deg, opacity });

/** `null` for an item that keeps still. */
export function poseAt(keys: MotionKey[] | undefined, at: number): Pose | null {
  if (!keys?.length) return null;
  const next = keys.findIndex((k) => k.at_ns > at);
  if (next <= 0) return poseOf(next === 0 ? keys[0] : keys[keys.length - 1]);
  const [a, b] = [keys[next - 1], keys[next]];
  const u = (at - a.at_ns) / Math.max(b.at_ns - a.at_ns, 1);
  const x = a.easing === 'step' ? 0 : a.easing === 'linear' ? u : u * u * (3 - 2 * u);
  const mix = (p: number, q: number) => p + (q - p) * x;
  return {
    center_norm: { x: mix(a.center_norm.x, b.center_norm.x), y: mix(a.center_norm.y, b.center_norm.y) },
    scale: a.scale * Math.pow(b.scale / a.scale, x),
    rotation_deg: mix(a.rotation_deg, b.rotation_deg),
    opacity: mix(a.opacity, b.opacity),
  };
}

export const keyNear = (keys: MotionKey[], at: number): MotionKey | null =>
  keys.reduce<MotionKey | null>((best, k) => (Math.abs(k.at_ns - at) < Math.min(MOTION_GAP_NS, best ? Math.abs(best.at_ns - at) : Infinity) ? k : best), null);

/** `keys` with `pose` at `at`: the key there changes, or a new one is made. */
export function withKey(keys: MotionKey[], at: number, pose: Pose): MotionKey[] {
  const here = keyNear(keys, at);
  if (here) return keys.map((k) => (k === here ? { ...k, ...pose } : k));
  const before = [...keys].reverse().find((k) => k.at_ns < at);
  const key = { ...pose, at_ns: Math.round(at), easing: before?.easing ?? ('ease_in_out' as const) };
  return [...keys, key].sort((a, b) => a.at_ns - b.at_ns);
}

export interface Move { id: string; name: string; keys: (len_ns: number, home: PointF) => MotionKey[] }

const key = (at_ns: number, center_norm: PointF, patch: Partial<MotionKey> = {}): MotionKey => ({ at_ns: Math.round(at_ns), center_norm, scale: 1, rotation_deg: 0, opacity: 1, easing: 'ease_in_out', ...patch });

/** Ready-made moves; each uses the item's whole length, or its first and last second. */
export const MOVES: Move[] = [
  { id: 'grow', name: 'Slowly Grow', keys: (len, c) => [key(0, c, { easing: 'linear' }), key(len, c, { scale: 1.25 })] },
  { id: 'shrink', name: 'Slowly Shrink', keys: (len, c) => [key(0, c, { scale: 1.25, easing: 'linear' }), key(len, c)] },
  { id: 'fly_in', name: 'Fly In', keys: (len, c) => [key(0, { x: -0.6, y: c.y }), key(Math.min(8e8, len / 2), c)] },
  { id: 'fly_out', name: 'Fly Out', keys: (len, c) => [key(len - Math.min(8e8, len / 2), c), key(len, { x: 1.6, y: c.y })] },
  { id: 'across', name: 'Across', keys: (len, c) => [key(0, { x: -0.5, y: c.y }, { easing: 'linear' }), key(len, { x: 1.5, y: c.y })] },
  { id: 'spin_in', name: 'Spin In', keys: (len, c) => [key(0, c, { scale: 0.05, rotation_deg: -360, opacity: 0 }), key(Math.min(8e8, len / 2), c)] },
];

/** Where an item is and how it looks: its own place, or for a moment of one that moves, that. */
export interface Spot { center_norm: PointF; size: number; rotation_deg: number; opacity: number }

export function spotAt(own: Spot, keys: MotionKey[] | undefined, at: number): Spot {
  const p = poseAt(keys, at);
  return p ? { center_norm: p.center_norm, size: own.size * p.scale, rotation_deg: own.rotation_deg + p.rotation_deg, opacity: own.opacity * p.opacity } : own;
}

/** How far into an item the time `tl` on the timeline is; before and after it, its ends. */
export const within = (item: { start_tl_ns: number; end_tl_ns: number }, tl: number): number =>
  Math.max(Math.min(tl, item.end_tl_ns) - item.start_tl_ns, 0);

/** What changes on the item so that it is at `next` at `at`: its own place, or once it moves, the
 *  key there. */
export function spotted(own: Spot, keys: MotionKey[] | undefined, at: number, next: Spot): { own: Spot; motion: MotionKey[] } {
  if (!keys?.length) return { own: next, motion: [] };
  const { min, max } = MOTION_SCALE;
  const pose = {
    center_norm: next.center_norm,
    scale: Math.min(Math.max(next.size / own.size, min), max),
    rotation_deg: next.rotation_deg - own.rotation_deg,
    opacity: own.opacity > 0 ? Math.min(next.opacity / own.opacity, 1) : 1,
  };
  return { own, motion: withKey(keys, at, pose) };
}

/** The keys of an item whose start moves by `by` while the moments stay where they are. */
export function keysFrom(keys: MotionKey[], by: number): MotionKey[] {
  if (by <= 0 || keys.some((k) => k.at_ns === by) || !keys.some((k) => k.at_ns < by)) return keys.filter((k) => k.at_ns >= by).map((k) => ({ ...k, at_ns: k.at_ns - by }));
  const under = [...keys].reverse().find((k) => k.at_ns < by)!;
  return [{ ...under, ...poseAt(keys, by)!, at_ns: 0 }, ...keys.filter((k) => k.at_ns > by).map((k) => ({ ...k, at_ns: k.at_ns - by }))];
}
