// Ready-made looks for captions, and the word being said (mirrors sc_core::captions, ADR-132).

import list from './captionlooks.json' with { type: 'json' };
import { fillColor, rgbaCss, type SpokenKind, type TextStyle } from './text.ts';

export interface CaptionLook { id: string; name: string; reveals: boolean; style: TextStyle }
export const CAPTION_LOOKS = list as unknown as CaptionLook[];

export const SPOKEN: [SpokenKind, string][] = [
  ['color', 'Changes Colour'],
  ['said', 'Fills Up'],
  ['box', 'Gets a Box'],
  ['grow', 'Grows'],
  ['alone', 'Shows Alone'],
];

export const isCaption = (item: object): boolean => 'caption' in item && !!item.caption;

/** The look as CSS, for its button: the text, and the word being said in it. */
export function lookCss(s: TextStyle, px: number): { text: string; word: string } {
  const k = px / s.size_1080;
  const ring = s.outline ? `-webkit-text-stroke:${Math.max(s.outline.width_1080 * k, 0.6)}px ${rgbaCss(s.outline.color)};paint-order:stroke fill;` : '';
  const shade = s.glow ? `text-shadow:0 0 ${s.glow.radius_1080 * k}px ${rgbaCss(s.glow.color)};` : s.shadow ? `text-shadow:0 1px 2px ${rgbaCss(s.shadow.color)};` : '';
  const back = s.background ? `background:${rgbaCss(s.background.color)};border-radius:3px;padding:0 4px;` : '';
  const text = `font-family:'${s.font_family}',system-ui;font-weight:${s.weight};font-size:${px}px;color:${rgbaCss(fillColor(s.fill))};${s.uppercase ? 'text-transform:uppercase;' : ''}${ring}${shade}${back}`;
  const w = s.spoken;
  if (!w || w.kind === 'alone') return { text, word: '' };
  if (w.kind === 'box') return { text, word: `background:${rgbaCss(w.color)};color:${rgbaCss(w.ink ?? fillColor(s.fill))};border-radius:3px;padding:0 3px;` };
  return { text, word: `color:${rgbaCss(w.color)};${w.kind === 'grow' ? 'display:inline-block;transform:scale(1.18);' : ''}` };
}
