// A phone as the recording's camera or microphone (ADR-086): what the Panel, the bar, the Saved
// window and the editor say about it. The app sends `capture-changed` ({captures, phones}) and the
// Panel asks `link_captures` for the paired phones that offer a role.

import type { LinkCapture, LinkCaptures, LinkPhone } from './appinfo.ts';

export type PhoneRole = 'mic' | 'camera';

/** A paired phone waiting in "Record for this Mac" (Bonjour TXT `cap`). */
export interface CapturePhone {
  id: string;
  name: string;
  online: boolean;
  /** `m`, `c` or `mc`. */
  capture?: string | null;
}

/** The menu value of a phone: `phone:<id>`. */
export const PHONE_PREFIX = 'phone:';
export const phoneValue = (id: string) => PHONE_PREFIX + id;
export const phoneOf = (value: string | null | undefined) =>
  value && value.startsWith(PHONE_PREFIX) ? value.slice(PHONE_PREFIX.length) : null;

export const phoneLabel = (name: string) => `${name} (simple-capture)`;

const offers = (p: CapturePhone, role: PhoneRole) => p.online && (p.capture ?? '').includes(role === 'mic' ? 'm' : 'c');

/** The phones a menu lists for `role`: those offering it now, and the chosen one even when it does not. */
export function phoneOptions(phones: CapturePhone[], role: PhoneRole, chosen: string | null | undefined): { id: string; label: string }[] {
  return phones.filter((p) => offers(p, role) || p.id === chosen).map((p) => ({ id: p.id, label: phoneLabel(p.name) }));
}

const ROLE_TEXT: Record<PhoneRole, string> = { mic: 'Mic for Mac', camera: 'Camera for Mac' };

/** The status line under a menu with a phone chosen. */
export function phoneStatus(phone: LinkPhone | null | undefined, name: string, role: PhoneRole): { ready: boolean; text: string } {
  const offered = role === 'mic' ? phone?.mic === true : typeof phone?.camera === 'string';
  if (phone?.connected && phone.ready && offered) {
    if (role === 'camera') return { ready: true, text: `Ready · ${phone.camera} camera` };
    return { ready: true, text: 'Ready' };
  }
  return { ready: false, text: `Open simple-capture on ${name} and choose ${ROLE_TEXT[role]}` };
}

export type ChipTone = 'ok' | 'away' | 'stopped';

const LIVE = new Set(['arming', 'armed', 'recording', 'stopping']);

/** The bar's phone chip while recording: green while it records, amber while unreachable (it keeps recording), red once it stopped on its own. */
export function chip(c: LinkCapture): { tone: ChipTone; text: string } | null {
  if (c.stage === 'failed') return { tone: 'stopped', text: c.error ?? `${c.name} stopped` };
  if (!LIVE.has(c.stage)) return null;
  const phoneState = c.phone?.state;
  if (c.connected && (phoneState === 'failed' || (c.ended && c.ended !== 'stopped'))) {
    return { tone: 'stopped', text: `${c.name} stopped: ${endedText(c.ended ?? 'failed')}` };
  }
  if (!c.connected) return { tone: 'away', text: `${c.name} can’t be reached; it keeps recording` };
  return { tone: 'ok', text: `${c.name} is recording` };
}

export function endedText(ended: string): string {
  if (ended === 'no_space') return 'out of space';
  if (ended === 'mac_lost') return 'lost this Mac';
  if (ended === 'user') return 'stopped on the phone';
  if (ended === 'interrupted:call') return 'a phone call';
  if (ended === 'interrupted:locked') return 'the phone was locked';
  if (ended.startsWith('interrupted')) return 'interrupted';
  return ended;
}

const sameDir = (a: string | null | undefined, b: string | null | undefined) => !!a && !!b && a === b;

export function waitingFor(all: LinkCaptures | null | undefined, dir: string | null | undefined): LinkCapture[] {
  return (all?.captures ?? []).filter((c) => sameDir(c.project_dir, dir) && !['merged', 'cancelled'].includes(c.stage));
}

export function savedText(waiting: LinkCapture[]): string | null {
  const c = waiting.find((x) => x.stage !== 'failed');
  if (!c) return null;
  return `Adding ${c.name}’s recording…`;
}

/** The editor's banner for the open project: on its way, ready to reload, or failed. */
export function bannerFor(waiting: LinkCapture[]): { text: string; reload: boolean } | null {
  const ready = waiting.find((c) => c.stage === 'pulled');
  if (ready) return { text: `${ready.name}’s recording is ready`, reload: true };
  const failed = waiting.find((c) => c.stage === 'failed');
  const going = waiting.find((c) => c.stage !== 'failed');
  if (going) return { text: `Adding ${going.name}’s recording…`, reload: false };
  if (failed) return { text: failed.error ?? `${failed.name}’s recording could not be added.`, reload: false };
  return null;
}

/** `stage-phone` (ADR-088). */
export interface StagePhone {
  name: string;
  picture: boolean;
  lost: boolean;
}

export interface StageTake {
  phone_camera: string | null;
}

export const isStageTake = (v: unknown): v is StageTake | null =>
  v === null || (typeof v === 'object' && (typeof (v as StageTake).phone_camera === 'string' || (v as StageTake).phone_camera === null));

export function stageSettings<T extends { phone_camera?: string | null }>(st: T, take: StageTake | null | undefined): T {
  return take ? { ...st, phone_camera: take.phone_camera } : st;
}

export function withoutPhone<T extends { camera?: string | null; mic?: string | null; phone_camera?: string | null; phone_mic?: string | null }>(
  snap: T,
  device: string,
  fallbackMic: string | null,
): T {
  const out = { ...snap };
  if (out.phone_camera === device) {
    out.phone_camera = null;
    out.camera = null;
  }
  if (out.phone_mic === device) {
    out.phone_mic = null;
    out.mic = fallbackMic;
  }
  return out;
}

export function stageHasBubble(st: { camera?: string | null; phone_camera?: string | null; source?: { kind: string } | null }): boolean {
  return (!!st.camera || !!st.phone_camera) && st.source?.kind !== 'camera';
}

export function phoneBubbleText(p: StagePhone | null | undefined): { title: string; note: string | null } | null {
  if (!p || p.picture) return null;
  return { title: `${p.name} camera`, note: p.lost ? 'No picture' : null };
}

export const isStagePhone = (v: unknown): v is StagePhone | null =>
  v === null || (typeof v === 'object' && typeof (v as StagePhone).name === 'string' && typeof (v as StagePhone).picture === 'boolean');
