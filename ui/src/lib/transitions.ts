// How one clip takes over from the one before it (mirrors sc_core's Transition, ADR-123).

import type { Clip } from './editor.ts';

export interface Transition { kind: string; len_ns: number }

export const TRANSITIONS: [string, string][] = [
  ['dissolve', 'Dissolve'],
  ['black', 'Fade Through Black'],
  ['white', 'Fade Through White'],
  ['slide', 'Slide'],
  ['slide_up', 'Slide Up'],
  ['wipe', 'Wipe'],
];
export const TRANSITION_LEN = { min: 100_000_000, max: 2_000_000_000, start: 500_000_000 } as const;
export const FADE_MAX_NS = 5_000_000_000;

export const transitionName = (kind: string): string => TRANSITIONS.find(([k]) => k === kind)?.[1] ?? 'Other';

export const transitionTitle = (t: Transition): string => `${transitionName(t.kind)}, ${(t.len_ns / 1e9).toFixed(1)} s`;

export function cuts(clips: Clip[]): Clip[] {
  return clips.filter((c, i) => i > 0 && !c.hidden && !clips[i - 1].hidden);
}
