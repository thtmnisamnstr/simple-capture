import { call } from './appinfo.ts';

export interface Notes {
  text: string;
  font_px: number;
  lines_per_min: number;
  follow_recording: boolean;
}

export const LINE_HEIGHT = 1.45;

export const notesApi = {
  get: () => call<Notes>('notes'),
  save: (notes: Notes) => call<void>('notes_save', { notes }),
  toggle: () => call<{ shown: boolean }>('notes_toggle'),
};

/** Where the text has scrolled to after `ms`. `shown` is where it really is: when someone scrolled
 *  by hand in the meantime, reading goes on from there. */
export function rollTo(at: number, shown: number, ms: number, n: Notes): number {
  const from = Math.abs(shown - at) > 2 ? shown : at;
  return from + (n.lines_per_min / 60_000) * n.font_px * LINE_HEIGHT * Math.min(ms, 250);
}
