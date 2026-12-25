// Captions in the editor (docs/IOS_PLAN.md D7.3, G.7, ADR-079): the `captions_*` editor actions
// and the panel's wording, which matches the iPhone and iPad app's Captions panel.

import { invoke } from '@tauri-apps/api/core';
import { errorText, inTauri, viaMock } from './api.ts';
import type { DocUpdate } from './editor.ts';

export interface CaptionsMarker { v: number; track: string; locale: string; fingerprint: string }

export interface CaptionsStatus {
  available: boolean;
  track?: string | null;
  cached?: string[];
  count?: number;
  captions?: CaptionsMarker | null;
  fingerprint?: string;
  regenerate?: boolean;
  busy?: boolean;
}

export interface CaptionsLocale { id: string; installed: boolean }

export interface CaptionsLocales {
  available?: boolean;
  supported?: boolean;
  message?: string;
  locales?: CaptionsLocale[];
  auto?: string | null;
}

export interface CaptionsAuto {
  state: 'making' | 'done' | 'failed';
  project_dir: string;
  count?: number;
  error?: string;
}

export const AUTO = 'Caption new recordings';
export const AUTO_ABOUT = 'Each new recording with speech gets captions on this Mac, which you can edit or remove in the editor.';

export function autoText(a: CaptionsAuto): string | null {
  if (a.state === 'making') return 'Making captions…';
  if (a.state === 'failed') return `Captions could not be made. ${a.error ?? ''}`.trim();
  return a.count ? madeText(a.count) : null;
}

export interface CaptionsProgress { stage: 'reading' | 'recognizing' | 'downloading'; fraction?: number }

export interface CaptionsReady {
  kind: 'generate' | 'download';
  ok: boolean;
  locale: string;
  track?: string;
  project_dir?: string;
  words?: number;
  error?: string;
}

export type CaptionsApplied = DocUpdate & { count: number; locale: string; track: string };
export type CaptionsRemoved = DocUpdate & { removed: number };

function call<T>(action: string, args: Record<string, unknown> = {}): Promise<T> {
  return inTauri() ? invoke<T>('editor', { action, args }) : viaMock<T>('editor', { action, ...args });
}

export const captionsApi = {
  status: () => call<CaptionsStatus>('captions_status'),
  locales: () => call<CaptionsLocales>('captions_locales'),
  download: (locale: string) => call<CaptionsReady>('captions_download', { locale }),
  generate: (locale: string) => call<CaptionsReady>('captions_generate', { locale }),
  apply: (locale: string, track?: string, projectDir?: string) =>
    call<CaptionsApplied>('captions_apply', { locale, track: track ?? null, project_dir: projectDir ?? null }),
  remove: () => call<CaptionsRemoved>('captions_remove'),
  auto: (locale: string | null) => call<void>('captions_auto', { locale }),
};

export const CAPTIONS = 'Captions';
export const CAPTIONS_BUTTON = 'Captions…';
export const ABOUT = 'Turns the speech in this recording into captions. Recognition runs on this Mac; your sound never leaves it.';
export const UNSUPPORTED = 'Captions need macOS 26 or later.';
export const NO_SOUND = 'This recording has no sound to caption.';
export const DOWNLOAD = 'Download from Apple';
export const CHANGED_CLIPS = 'You changed the clips since these captions were made.';
export const REGENERATE = 'Regenerate';
export const GENERATE = 'Generate Captions';
export const GENERATE_AGAIN = 'Generate Again';
export const REMOVE = 'Remove Captions';

export function languageName(id: string, display = typeof navigator === 'undefined' ? 'en' : navigator.language): string {
  try {
    return new Intl.DisplayNames([display], { type: 'language' }).of(id) ?? id;
  } catch {
    return id;
  }
}

export function modelMissing(id: string): string {
  return `The speech model for ${languageName(id)} isn’t on this Mac yet. Apple provides it; your recording stays here.`;
}

/** The stored captions' language, else this Mac's own, else the same language elsewhere, else US
 * English, else the first. */
export function defaultLocale(stored: string | null | undefined, ids: string[], mine: string = typeof navigator === 'undefined' ? 'en-US' : navigator.language): string {
  if (stored && (ids.includes(stored) || ids.length === 0)) return stored;
  if (ids.includes(mine)) return mine;
  const lang = mine.split('-')[0];
  const same = ids.find((id) => id.startsWith(`${lang}-`));
  if (same) return same;
  if (ids.includes('en-US')) return 'en-US';
  return ids[0] ?? mine;
}

export function stageText(p: CaptionsProgress | 'placing' | 'removing' | 'checking'): string {
  if (p === 'placing') return 'Placing captions…';
  if (p === 'removing') return 'Removing captions…';
  if (p === 'checking') return 'Checking captions…';
  switch (p.stage) {
    case 'reading':
      return 'Reading the sound…';
    case 'recognizing':
      return 'Recognizing speech on this Mac…';
    case 'downloading':
      return `Downloading from Apple… ${Math.round((p.fraction ?? 0) * 100)} %`;
  }
}

export function madeText(count: number): string {
  return count === 0 ? 'No speech was found.' : count === 1 ? 'Made 1 caption.' : `Made ${count} captions.`;
}

export function removedText(count: number): string {
  return count === 1 ? 'Removed 1 caption.' : `Removed ${count} captions.`;
}

export function summaryText(count: number, last: string | null): string {
  if (count === 0) return last ?? 'No captions yet.';
  return `${count === 1 ? '1 caption.' : `${count} captions.`} Edit or restyle them with the Text tool.`;
}

export function captionsError(e: unknown, locale: string): string {
  const text = errorText(e);
  return locale ? text.split(locale).join(languageName(locale)) : text;
}

/** Runs to the end even when the panel closes meanwhile. */
export async function generateAndApply(locale: string): Promise<CaptionsApplied> {
  const r = await captionsApi.generate(locale);
  return captionsApi.apply(r.locale, r.track, r.project_dir);
}

/** Recognizes again only when no transcript is saved for the language. */
export function regenerate(locale: string, st: CaptionsStatus): Promise<CaptionsApplied> {
  return st.cached?.includes(locale) ? captionsApi.apply(locale, st.track ?? undefined) : generateAndApply(locale);
}
