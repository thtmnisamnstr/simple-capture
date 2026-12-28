// Text to speech in the editor (ADR-135): the `speech_*` editor actions, and what the Speech
// sheet and a sentence's controls say. The iPhone and iPad app has the same wording.

import { actionCall } from './api.ts';
import type { DocUpdate, EditorTrack, Sound } from './editor.ts';

export interface SayAs { word: string; say: string }
export interface SpokenWord { start_ns: number; end_ns: number; text: string }
export interface SpeechLine { start_ns: number; end_ns: number; ends_paragraph?: boolean; words: SpokenWord[] }
/** What a sound track says and when (Rust `sc_core::speech::Speech`), in the time of its file. */
export interface Speech { text: string; voice: string; speed: number; say_as?: SayAs[]; lines: SpeechLine[] }

export interface Asked { text: string; voice: string; speed: number; say_as: SayAs[] }
export interface Voice { id: string; name: string; accent: 'american' | 'british'; woman: boolean }
export interface Look { lines: { text: string; ends_paragraph: boolean }[]; guessed: string[]; left_out: string[]; seconds: number }
export interface SpeechStatus { words: number; count: number; stale: boolean }

const call = actionCall('editor');

export const speechApi = {
  voices: () => call<{ ready: boolean; voices: Voice[] }>('speech_voices'),
  look: (asked: Asked) => call<Look>('speech_look', { asked }),
  /** What to ask `sc://speech/<n>.wav` for; null when another took its place. */
  listen: (asked: Asked, line: number) => call<number | null>('speech_listen', { asked, line }),
  stop: () => call<void>('speech_stop'),
  close: () => call<void>('speech_close'),
  /** Resolves to null when the person cancels; what was added comes as `editor-add`. */
  add: (asked: Asked, how: { instead?: string; at_markers?: boolean; captions?: boolean }) => call<unknown>('speech_add', { asked, ...how }),
  status: () => call<SpeechStatus>('speech_status'),
  caption: () => call<DocUpdate & { count: number }>('speech_caption'),
  uncaption: () => call<DocUpdate & { count: number }>('speech_uncaption'),
};

export const NOT_BUILT = 'Text to speech isn’t part of this copy of simple-capture.';
export const SPEED = { min: 0.5, max: 2, step: 0.05 };
const FIRST_VOICE = 'af_heart';

export const emptyAsked = (voice = FIRST_VOICE, speed = 1): Asked => ({ text: '', voice, speed, say_as: [] });

export const askedOf = (s: Speech): Asked => ({ text: s.text, voice: s.voice, speed: s.speed, say_as: (s.say_as ?? []).map((w) => ({ ...w })) });

export const cleanAsked = (a: Asked): Asked => ({
  ...a,
  say_as: a.say_as.map((w) => ({ word: w.word.trim(), say: w.say.trim() })).filter((w) => w.word && w.say),
});

export function lookText(l: Look): string {
  if (!l.lines.length) return 'Nothing to say yet.';
  const n = l.lines.length;
  const s = Math.max(1, Math.round(l.seconds));
  const long = s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`;
  return `${n === 1 ? '1 sentence' : `${n} sentences`}, about ${long}`;
}

export const leftOutText = (words: string[]): string =>
  `${words.map((w) => `“${w}”`).join(', ')} ${words.length === 1 ? 'isn’t' : 'aren’t'} in English letters and will be left out.`;

export const speechOf = (tracks: EditorTrack[], s: Sound): Speech | null => tracks.find((t) => t.id === s.track_id)?.speech ?? null;

export interface HeardWord extends SpokenWord { /** Where the file can be cut before it. */ cut_ns: number }

export function wordsIn(speech: Speech, s: Pick<Sound, 'src_in_ns' | 'src_out_ns'>): HeardWord[] {
  return speech.lines.flatMap((l) =>
    l.words.flatMap((w, i) => {
      const middle = w.start_ns + (w.end_ns - w.start_ns) / 2;
      if (middle < s.src_in_ns || middle >= s.src_out_ns) return [];
      const before = l.words[i - 1];
      const cut = before ? before.end_ns + Math.floor(Math.max(0, w.start_ns - before.end_ns) / 2) : l.start_ns;
      return [{ ...w, cut_ns: Math.max(cut, s.src_in_ns) }];
    }),
  );
}

export const sayText = (words: SpokenWord[]): string => words.map((w) => w.text).join(' ');

export const heardAt = (s: Sound, src: number): number => s.start_tl_ns + Math.round(((src - s.src_in_ns) * (s.speed?.den ?? 1)) / (s.speed?.num ?? 1));

export function overrunText(end: number, total: number): string | null {
  const over = (end - total) / 1e9;
  if (over < 0.05) return null;
  return `The speech goes on for ${over < 10 ? over.toFixed(1) : Math.round(over)} s after the video ends, and that part isn’t heard. Speak faster, shorten the text, or hold the last frame.`;
}

export const captionsText = (st: SpeechStatus): string =>
  st.count === 0 ? 'No captions from the text yet.' : st.stale ? 'The speech changed since its captions were made.' : st.count === 1 ? '1 caption from the text.' : `${st.count} captions from the text.`;
