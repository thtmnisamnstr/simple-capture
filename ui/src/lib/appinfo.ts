// The `app` command: About, licenses, the self-test and the Library.

import { invoke } from '@tauri-apps/api/core';
import { inTauri, viaMock } from './api.ts';
import { basename, formatBytes, scUrl } from './format.ts';

export interface LicenseFile { name: string; path: string; html: boolean }
export interface LicenseEntry { title: string; license: string; note: string; files: LicenseFile[]; source?: boolean }
export interface AboutInfo { version: string; os: string; arch: string; licenses: LicenseEntry[] }
export interface DiagnosticsDone {
  passed: number;
  failed: number;
  skipped: number;
  text: string;
  report: string | null;
  error: string | null;
}

export interface LibraryItem {
  dir: string;
  title: string;
  created_at: string;
  state: 'recording' | 'finalized' | 'recovered' | 'damaged' | string;
  duration_ns: number | null;
  edited_ns: number;
  bytes: number;
  has_camera: boolean;
  modified_s: number;
  recovery?: { dropped?: { track_id?: string; segment_id?: string; reason?: string }[]; notes?: string[] };
  /** Set when project.json can't be read (damaged, or made by a newer version): only Show and Move to Trash apply. */
  unreadable?: string;
}
export interface Library { root: string; free_bytes: number | null; items: LibraryItem[] }

export function call<T>(action: string, args: Record<string, unknown> = {}): Promise<T> {
  return inTauri() ? invoke<T>('app', { action, args }) : viaMock<T>('app', { action, ...args });
}

export interface RecordingDevices {
  camera: string | null;
  mic: string | null;
}

export const appApi = {
  recordingDevices: () => call<RecordingDevices>('recording_devices'),
  switchDevice: (kind: keyof RecordingDevices, id: string) => call<RecordingDevices>('switch_device', { kind, id }),
  about: () => call<AboutInfo>('about'),
  recStatus: () => call<{ paused: boolean; elapsed_ns: number }>('rec_status'),
  trayItem: (id: string) => call<unknown>('tray_item', { id }),
  licenseText: (path: string) => call<string>('license_text', { path }),
  openPrivacyPolicy: () => call<null>('open_privacy_policy'),
  openSourceRelease: () => call<null>('open_source_release'),
  runDiagnostics: () => call<null>('diagnostics_run'),
  library: () => call<Library>('library'),
  trash: (name: string) => call<null>('library_trash', { name }),
  item: (name: string) => call<LibraryItem | null>('library_item', { name }),
  rename: (name: string, title: string) => call<{ dir: string }>('library_rename', { name, title }),
  duplicate: (name: string) => call<{ dir: string }>('library_duplicate', { name }),
  exportFrom: (name: string) => call<null>('library_export', { name }),
  /** Asks for a `.sc` folder and copies it into the Library; `null` when the person cancels. */
  importFolder: () => call<{ dir: string } | null>('library_import'),
  /** macOS: asks for a video and imports it as a new project (ADR-092); `null` when the person cancels. */
  importVideo: () => call<{ started: boolean } | null>('library_import_video'),
  cancelImportVideo: () => call<null>('library_import_video_cancel'),
  /** The system share menu (AirDrop, Messages, Mail …) for a Library recording, under `at` (ADR-077). */
  shareProject: (name: string, window: ShareWindow, at: SharePoint) => call<null>('library_share', { name, window, ...at }),
  /** The same for an exported file. */
  shareFile: (path: string, window: ShareWindow, at: SharePoint) => call<null>('share_file', { path, window, ...at }),
};

export type ShareWindow = 'library' | 'editor';
export interface SharePoint { x: number; y: number }
/** The macOS-only button that opens the share menu. */
export const SHARE = 'Share…';

/** Where the share menu hangs: under the clicked button, in window points. */
export function shareAt(e: MouseEvent): SharePoint {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  return { x: Math.max(0, Math.round(r.left)), y: Math.max(0, Math.round(r.bottom)) };
}

/** What the Library says after a `.sc` package was opened (double-click or AirDrop). */
export function openedText(v: { dir?: string; error?: string; path?: string }): string | null {
  if (v.dir) return null;
  const name = v.path ? (v.path.split('/').pop() ?? v.path).replace(/\.sc$/, '') : 'This recording';
  return `“${name}” couldn’t be added: ${v.error ?? 'it can’t be read.'}`;
}

/** The Library footer button that copies a recording folder in. */
export const ADD_FROM_FOLDER = 'Add from folder…';

/** What the "Add from folder…" button does: the new recording's folder, or `null` when cancelled. */
export async function addFromFolder(): Promise<string | null> {
  const r = await appApi.importFolder();
  return r?.dir ?? null;
}

/** The Library footer button (and File menu item) that turns a video into a new project. */
export const IMPORT_VIDEO = 'Import Video…';

/** A `video-import` event: one import's progress, or the queue going idle (ADR-092). */
export interface VideoImport {
  state: 'preparing' | 'queued' | 'done' | 'failed' | 'cancelled' | 'idle';
  name?: string;
  fraction?: number;
  waiting?: number;
  error?: string;
  dir?: string;
}

export function importProgressText(v: { name?: string; fraction?: number; waiting?: number }): string {
  const pct = Math.round(Math.min(Math.max(v.fraction ?? 0, 0), 1) * 100);
  const what = v.name ? `“${v.name}”` : 'the clip';
  const more = v.waiting ? ` · ${v.waiting} more waiting` : '';
  return `Preparing ${what}… ${pct}%${more}`;
}

export function importFailedText(v: { name?: string; error?: string }): string {
  const why = v.error ?? 'The clip could not be imported.';
  return v.name ? `“${v.name}”: ${why}` : why;
}

/** Files a drop on the Library can take: videos to import and `.sc` projects to add. */
export function droppable(path: string): boolean {
  return /\.(mp4|mov|m4v|sc)\/?$/i.test(path);
}

export type LineKind = 'pass' | 'fail' | 'skip' | 'head' | 'info';

export function lineKind(line: string): LineKind {
  const t = line.trimStart();
  if (t.startsWith('PASS ')) return 'pass';
  if (t.startsWith('FAIL ')) return 'fail';
  if (t.startsWith('SKIP ')) return 'skip';
  return line.startsWith(' ') ? 'info' : 'head';
}

export function posterUrl(dir: string, ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent): string {
  return `${scUrl('poster', ua)}/${encodeURIComponent(basename(dir))}.png`;
}

export const folderName = basename;

/** "Today 10:47", "Yesterday 18:02" or "Nov 3, 2026 09:15" from an RFC 3339 time. */
export function whenLabel(rfc3339: string, now: Date = new Date()): string {
  const d = new Date(rfc3339);
  if (Number.isNaN(d.getTime())) return rfc3339;
  const time = d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(now) - day(d)) / 86_400_000);
  if (diff === 0) return `Today ${time}`;
  if (diff === 1) return `Yesterday ${time}`;
  return `${d.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' })} ${time}`;
}

export type LibrarySort = 'newest' | 'oldest' | 'longest' | 'largest' | 'name';

export const LIBRARY_SORTS: { value: LibrarySort; label: string }[] = [
  { value: 'newest', label: 'Newest First' },
  { value: 'oldest', label: 'Oldest First' },
  { value: 'longest', label: 'Longest First' },
  { value: 'largest', label: 'Largest First' },
  { value: 'name', label: 'Name' },
];

/** The item can be opened, renamed and exported: it loads and is not still recording. */
export const isEditable = (i: LibraryItem): boolean => !i.unreadable && i.state !== 'recording';

export const itemLength = (i: LibraryItem): number => (i.edited_ns > 0 ? i.edited_ns : (i.duration_ns ?? 0));

export function sortItems(items: LibraryItem[], by: LibrarySort): LibraryItem[] {
  const newest = (a: LibraryItem, b: LibraryItem) => b.created_at.localeCompare(a.created_at);
  const cmp: Record<LibrarySort, (a: LibraryItem, b: LibraryItem) => number> = {
    newest,
    oldest: (a, b) => -newest(a, b),
    longest: (a, b) => itemLength(b) - itemLength(a) || newest(a, b),
    largest: (a, b) => b.bytes - a.bytes || newest(a, b),
    name: (a, b) => a.title.localeCompare(b.title, undefined, { numeric: true, sensitivity: 'base' }) || newest(a, b),
  };
  return [...items].sort(cmp[by]);
}

/** Finder-style selection: a plain click picks one, ⌘ toggles one, ⇧ extends from the anchor. */
export function clickSelect(
  order: string[],
  selected: string[],
  anchor: string | null,
  target: string,
  mods: { toggle: boolean; extend: boolean },
): { selected: string[]; anchor: string } {
  if (mods.extend && anchor && order.includes(anchor)) {
    const [a, b] = [order.indexOf(anchor), order.indexOf(target)].sort((x, y) => x - y);
    const range = order.slice(a, b + 1);
    const base = mods.toggle ? selected.filter((d) => !range.includes(d)) : [];
    return { selected: [...base, ...range], anchor };
  }
  if (mods.toggle) {
    const on = selected.includes(target);
    return { selected: on ? selected.filter((d) => d !== target) : [...selected, target], anchor: target };
  }
  return { selected: [target], anchor: target };
}

// The device link (docs/IOS_PLAN.md D6.3, ADR-074, ADR-075, ADR-076): copy projects and exported
// videos both ways between this Mac and every paired iPhone, iPad and Mac.

export type OtherCopy = 'same' | 'newer' | 'older' | 'both';

export function otherCopyText(other: OtherCopy | null | undefined): string | null {
  if (other === 'newer') return 'Changed later than the copy in your Library';
  if (other === 'older') return 'Older than the copy in your Library';
  if (other === 'both') return 'This and the copy in your Library were each changed';
  return null;
}

export interface LinkDevice { id: string; name: string; model: string; online: boolean; role?: 'phone' | 'mac' | 'peer' | string; pair_key?: boolean }
export interface LinkProject {
  id: string;
  name: string;
  title: string;
  created_at: string;
  duration_ns: number;
  bytes: number;
  rev: string | null;
  state: 'ready' | 'recording' | 'busy' | string;
  poster: { bytes: number; sha256: string } | null;
  /** 'same': this copy is in the Library; 'other': another copy is (Copy again); null: not here. */
  on_mac: 'same' | 'other' | null;
  other?: OtherCopy | null;
}
export interface LinkExport { id: string; name: string; bytes: number; created_at: string; kind: 'video' | 'gif' | string }
export interface LinkListing<T> { device: string; items: T[]; error: { code: string; message: string } | null }
/** `receive`: another device sent something to this Mac while it was sharing (ADR-076). */
export type LinkOp = 'pull' | 'pull_export' | 'push' | 'receive';
export interface LinkTransfer {
  op: LinkOp;
  device: string;
  id: string;
  kind: 'project' | 'export' | null;
  title: string;
  done_bytes: number;
  total_bytes: number;
  paused: boolean;
}
export interface LinkResult {
  op: LinkOp;
  ok: boolean;
  device: string;
  title: string;
  dir?: string;
  path?: string;
  name?: string;
  kind?: 'project' | 'export';
  already?: boolean;
  replaced?: boolean;
  /** `receive`: `sc_core::landing::Kept` (ADR-096). */
  kept?: 'changed' | 'gone';
  code?: string;
  message?: string;
  resumable?: boolean;
  /** `receive`: the sending device's name. */
  from?: string | null;
}
/** Pairing on screen: `show` is this Mac's typed code (never a QR code), `enter` waits for the device whose code was typed. */
export interface LinkPairing { mode?: 'show' | 'enter'; code?: string | null; name?: string; expires_s: number }
export interface LinkSharing {
  on: boolean;
  active: boolean;
  port?: number | null;
  peer?: { device?: string | null; name?: string | null; model?: string | null; role?: string | null } | null;
  error?: string | null;
  /** "Keep sharing while simple-capture is open" (ADR-078): remembered, on by default (ADR-081). */
  keep?: boolean;
  /** "Let paired devices control recording" (ADR-085): remembered, on by default. */
  remote?: boolean;
  /** A paired phone follows the recorder now. */
  remote_connected?: boolean;
  transfers?: LinkServed[];
}
/**
 * An item another device copies with this Mac while it shares (ADR-091): `receiving` is a push
 * to this Mac, `sending` a project or video copied from it. Bytes come with `link-serve-progress`.
 */
export interface LinkServed {
  id: string;
  dir: 'receiving' | 'sending';
  kind: 'project' | 'export' | string;
  title: string;
  device?: string | null;
  /** The other device's name. */
  from?: string | null;
  done_bytes?: number;
  total_bytes?: number;
}
export interface LinkServedProgress extends LinkServed { bps: number }
export interface LinkState {
  available: boolean;
  running?: boolean;
  browse?: 'starting' | 'ready' | 'denied' | 'failed' | null;
  devices?: LinkDevice[];
  pairing?: LinkPairing | null;
  pair_error?: string | null;
  projects?: Record<string, LinkListing<LinkProject>>;
  exports?: Record<string, LinkListing<LinkExport>>;
  transfer?: LinkTransfer | null;
  result?: LinkResult | null;
  sharing?: LinkSharing;
}
export interface LinkProgress extends LinkTransfer { bps: number }

/** A phone recording for a Mac recording (ADR-086), as the Mac follows it. */
export interface LinkCapture {
  device: string;
  name: string;
  session: string;
  mic: boolean;
  camera: 'front' | 'back' | string | null;
  project_dir: string | null;
  stage: 'arming' | 'armed' | 'recording' | 'stopping' | 'stopped' | 'pulling' | 'pulled' | 'merged' | 'failed' | 'cancelled' | string;
  connected: boolean;
  phone: LinkPhone | null;
  ended: string | null;
  error: string | null;
  done_bytes: number;
  total_bytes: number | null;
}
/** A phone's last `cap_state`: whether it is reachable and waiting in "Record for this Mac". */
export interface LinkPhone {
  device: string;
  connected: boolean;
  ready?: boolean;
  state?: string;
  session?: string;
  mic?: boolean;
  camera?: 'front' | 'back' | string | null;
  free_bytes?: number;
  warning?: string;
  ended?: string;
}
export interface LinkCaptures {
  available?: boolean;
  captures?: LinkCapture[];
  phones?: Record<string, LinkPhone>;
  /** The paired devices the helper lists; `capture` is a phone's TXT `cap` (`m`, `c`, `mc`). */
  devices?: { id: string; name: string; online: boolean; capture?: string | null }[];
}

export interface LinkStatus {
  available: boolean;
  on?: boolean;
  keep?: boolean;
  active?: boolean;
  browse?: LinkState['browse'];
  remote?: boolean;
  remote_connected?: boolean;
}

export const linkApi = {
  open: () => call<LinkState>('link_open'),
  /** Whether this Mac shares, without starting the link. */
  status: () => call<LinkStatus>('link_status'),
  close: () => call<null>('link_close'),
  pairBegin: () => call<null>('link_pair_begin'),
  pairCancel: () => call<null>('link_pair_cancel'),
  /** "Enter a code": pair with the device showing it (its typed code). */
  pairEnter: (code: string) => call<null>('link_pair_enter', { code }),
  /** "Let other devices copy with this Mac": serves only while the sheet is open. */
  serve: (on: boolean) => call<null>('link_serve', { on }),
  /** "Keep sharing while simple-capture is open": remembered across launches. */
  keep: (on: boolean) => call<null>('link_keep', { on }),
  /** "Let paired devices control recording" (ADR-085): remembered across launches. */
  remote: (on: boolean) => call<null>('link_remote', { on }),
  /** The phones chosen as the camera or microphone and the recordings' captures (ADR-086). */
  captures: () => call<LinkCaptures>('link_captures'),
  /** The editor's Reload: saves, adds the phones' recordings, reopens. */
  captureReload: (projectDir: string) => call<unknown>('link_capture_reload', { project_dir: projectDir }),
  /** "Send Code with AirDrop…": the share menu for the shown code as a `.scpair` file. */
  shareCode: (at: SharePoint) => call<null>('link_share_code', { window: 'library', ...at }),
  projects: (device: string) => call<LinkListing<LinkProject> | LinkState>('link_projects', { device }),
  exports: (device: string) => call<LinkListing<LinkExport> | LinkState>('link_exports', { device }),
  pull: (device: string, project: string) => call<null>('link_pull', { device, project }),
  pullExport: (device: string, exportId: string) => call<null>('link_pull_export', { device, export: exportId }),
  /** A Library recording, by its folder name. */
  pushProject: (device: string, name: string) => call<null>('link_push', { device, kind: 'project', name }),
  /** A video file; without `path` the app asks for one. `null` when the person cancels. */
  pushVideo: (device: string, path?: string) => call<{ path: string } | null>('link_push', { device, kind: 'export', path: path ?? null }),
  /** Moves a downloaded phone video out of the cache; without `folder` the app asks for one. */
  saveExport: (path: string, folder?: string) => call<{ path: string } | null>('link_save_export', { path, folder: folder ?? null }),
  cancel: () => call<null>('link_cancel'),
  forget: (device: string) => call<null>('link_forget', { device }),
};

/** One copy in the person's iCloud (`sc_core::cloud::Entry`, ADR-101). */
export interface CloudItem {
  name: string;
  title: string;
  created_at?: string;
  duration_ns?: number;
  device_name: string;
  mine: boolean;
  copied_at: number;
  bytes: number;
  here_bytes: number;
  sent_bytes: number;
  in_library: boolean;
  other?: OtherCopy | null;
  problem?: string;
  usable: boolean;
}
export interface CloudOutcome {
  op: 'put' | 'take';
  title: string;
  ok: boolean;
  cancelled?: boolean;
  already?: boolean;
  dir?: string;
  error?: string;
}
export interface CloudStatus {
  /** This copy of the app is signed for iCloud; without it the Library offers none. */
  available: boolean;
  on?: boolean;
  /** iCloud Drive answers. */
  ready?: boolean;
  items?: CloudItem[];
  running?: { op: 'put' | 'take'; title: string; done_bytes: number; total_bytes: number };
  last?: CloudOutcome;
}

export const cloudApi = {
  status: () => call<CloudStatus>('cloud_status'),
  enable: (on: boolean) => call<null>('cloud_enable', { on }),
  put: (name: string) => call<null>('cloud_put', { name }),
  take: (item: string) => call<null>('cloud_take', { item }),
  cancel: () => call<null>('cloud_cancel'),
  remove: (item: string) => call<null>('cloud_remove', { item }),
};

export const CLOUD = 'iCloud…';
export const CLOUD_TITLE = 'iCloud';
export const COPY_TO_CLOUD = 'Copy to iCloud';
export const CLOUD_ABOUT =
  'Copy recordings between your devices when they aren’t near each other. Copies go through your own iCloud Drive and count toward its storage. Only the recordings you choose are copied.';
export const CLOUD_KEPT = 'A copy leaves iCloud once another device adds it, or after 30 days. Your Library keeps its own.';
export const CLOUD_OFF = 'iCloud Drive isn’t available. In System Settings, sign in to iCloud and turn on iCloud Drive.';

export const CLOUD_REMOVE_ASK = 'It isn’t in this Library. Delete it from iCloud for all your devices?';

/** Where a copy is, under its title. */
export function cloudItemText(i: CloudItem): string {
  if (i.problem) return i.problem;
  if (i.mine) {
    if (i.sent_bytes < i.bytes) return `Uploading · ${formatBytes(i.sent_bytes)} of ${formatBytes(i.bytes)}`;
    return `From this Mac · ${formatBytes(i.bytes)}`;
  }
  return `From ${i.device_name || 'another device'} · ${formatBytes(i.bytes)}`;
}

/** What the last copy came to; `null` for a cancelled one, which needs no words. */
export function cloudOutcomeText(o: CloudOutcome): string | null {
  if (o.cancelled) return null;
  if (!o.ok) return `“${o.title}” wasn’t copied. ${o.error ?? ''}`.trim();
  if (o.op === 'put') return `“${o.title}” is in iCloud. It uploads in the background.`;
  return o.already ? `“${o.title}” was already in the Library.` : `“${o.title}” is in the Library.`;
}

// One vocabulary with the iPhone and iPad app (ADR-078).
/** The Library footer button that opens Your Devices (macOS only). */
export const COPY_WITH_PHONE = 'Your Devices…';
export const YOUR_DEVICES = 'Your Devices';
/** The Library footer button for the selected recording. */
export const SEND_TO_PHONE = 'Send to Device…';
export const COPY_HERE = 'Copy Here';
export const SHARE_SWITCH = 'Let Other Devices Copy with This Mac';
export const REMOTE_SWITCH = 'Let paired devices control recording';
export const KEEP_SHARING = 'Keep sharing while simple-capture is open';
export const PAIR_DEVICE = 'Show a Code…';
export const ENTER_CODE = 'Enter a Code…';
export const SEND_CODE = 'Send Code with AirDrop…';
/** Where the phone app enters a code. */
export const PHONE_ENTER_CODE = 'Settings › Your Devices › Enter a Code';
/** Where videos from other devices land: the Library folder, which this Mac also shares. */
export const VIDEO_PLACE = 'the simple-capture folder';
export const SEND_VIDEO = 'Send a video…';
export const LOCAL_NETWORK_DENIED = 'To look for them, simple-capture needs Local Network, which you can change in System Settings under Privacy & Security > Local Network. Then open this sheet again.';
export const SHARING_NOTE =
  'Your Devices is on: your iPhone, iPad and other Macs on the same Wi-Fi can copy recordings with this Mac while simple-capture is open. macOS asks once about Local Network for this; if you say no, nothing else changes. To stop sharing, turn off “Let Other Devices Copy with This Mac” in Library › Your Devices.';
export const LOCAL_NETWORK_WHY =
  'Local Network: macOS also asks once when simple-capture starts, because your iPhone, iPad and other Macs can copy recordings with this Mac while it is open. It is used only between your own devices. The rest of the app works whatever you answer, and Library › Your Devices turns sharing off.';
const SHARING_NOTE_KEY = 'sc.sharing-note-seen';
type NoteStore = Pick<Storage, 'getItem' | 'setItem'>;

function noteStore(): NoteStore | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

/** The recorder's one-time note, while this Mac keeps sharing (ADR-081). */
export async function sharingNoteDue(store: NoteStore | null = noteStore()): Promise<boolean> {
  try {
    if (!store || store.getItem(SHARING_NOTE_KEY) === '1') return false;
  } catch {
    return false;
  }
  const s = await linkApi.status().catch(() => null);
  return !!s?.available && !!s.keep;
}

export function sharingNoteSeen(store: NoteStore | null = noteStore()) {
  try {
    store?.setItem(SHARING_NOTE_KEY, '1');
  } catch {
    /* only a convenience */
  }
}

/** ADR-091: a device paired by an earlier version shares this Mac's link key, so Forget cannot always lock it out. */
export const OLD_PAIRING = 'Paired by an earlier version of simple-capture: forgetting it here may not stop it reaching this Mac. To fix that, update simple-capture on it and pair again.';

export const PAUSED = 'Paused: open simple-capture on your iPhone or iPad with Your Devices on. The copy goes on by itself when it is back.';

export function deviceKind(model: string | undefined | null, role?: string | null): 'iPhone' | 'iPad' | 'Mac' {
  if (role === 'mac' || /^mac/i.test(model ?? '')) return 'Mac';
  return /ipad/i.test(model ?? '') ? 'iPad' : 'iPhone';
}

/** The kind of a listed device, by id. */
export function kindOf(devices: LinkDevice[], id: string | null | undefined): 'iPhone' | 'iPad' | 'Mac' {
  const d = devices.find((x) => x.id === id);
  return deviceKind(d?.model, d?.role);
}

/** "1:59" from the seconds left. */
export function countdown(seconds: number): string {
  const s = Math.max(0, Math.ceil(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

const PAIR_ERRORS: Record<string, string> = {
  expired: 'The code expired before the other device used it. Try again with a new code.',
  internal: 'The code could not be made. Try again.',
  bad_code: 'That isn’t a pairing code. Type the 10 characters the other device shows.',
  wrong_code: 'The code didn’t match. Check it on the other device and enter it again.',
  bad_key: 'The devices couldn’t agree on a key. Try again with a new code.',
  unsupported: 'The other device needs a newer simple-capture.',
  listen_failed: 'This Mac couldn’t wait for the other device. Check that Wi-Fi is on and try again.',
};

export function pairErrorText(code: string | null | undefined): string | null {
  return code ? (PAIR_ERRORS[code] ?? 'Pairing failed. Try again.') : null;
}

const FAILURES: Record<string, string> = {
  offline: 'The {kind} is not on this network. Open simple-capture on it with Your Devices on.',
  unknown_device: 'This {kind} is not paired any more. Pair it again.',
  no_space: 'There isn’t enough free space.',
  too_large: 'There isn’t enough free space on the {kind}.',
  busy: 'The {kind} is busy with another copy. Try again in a moment.',
  not_found: 'It is no longer on the {kind}.',
  not_ready: 'It is still being recorded or saved on the {kind}. Try again in a moment.',
  changed: 'It changed on the {kind} while it was being copied. Try again.',
  io: 'The copy was interrupted. Try again; it continues where it stopped.',
  background: 'simple-capture on the {kind} stayed closed. Open it and try again.',
  unknown_type: 'The simple-capture app on the {kind} needs an update for this.',
};

/** Why a device's projects or videos could not be listed. */
export function listingErrorText(e: { code: string; message: string }, devices: LinkDevice[], device: string | null | undefined): string {
  return ((e.code && FAILURES[e.code]) || e.message || 'The list could not be loaded. Try again.').replaceAll('{kind}', kindOf(devices, device));
}

/** Opening a `.scpair` file asks before pairing (ADR-082). */
export function pairAskTitle(name: string): string {
  return `Pair with “${name}”?`;
}
export const PAIR_ASK_BODY = 'Pair only with your own devices. A paired device can copy projects and videos to and from this Mac.';

/** What the sheet says when a copy ends; `null` for a cancelled copy. */
export function resultText(r: LinkResult, devices: LinkDevice[] = []): string | null {
  const kind = kindOf(devices, r.device);
  if (r.op === 'receive') {
    const from = r.from ? ` from ${r.from}` : '';
    if (!r.ok) return `“${r.title}”${from} couldn’t be taken: ${r.message ?? 'it failed.'}`;
    if (r.replaced && !r.already) return `“${r.title}” was updated${from}. The version it replaced is in the Trash.`;
    if (r.kept === 'changed' && !r.already) return `“${r.title}”${from} was added as a copy, because the one on this Mac has changed since it was sent.`;
    if (r.kind === 'export') return r.already ? `“${r.name ?? r.title}”${from} is already in ${VIDEO_PLACE}.` : `Received “${r.name ?? r.title}”${from}. It is in ${VIDEO_PLACE}.`;
    if (r.already) return `“${r.title}”${from} is already on this Mac.`;
    return `Received “${r.title}”${from}. It is in the Library.`;
  }
  if (r.ok) {
    if (r.op === 'push') return r.already ? `Already on your ${kind}` : 'Sent';
    if (r.op === 'pull_export') return r.already ? `“${r.name ?? r.title}” is already in ${VIDEO_PLACE}.` : `Copied “${r.name ?? r.title}” to ${VIDEO_PLACE}.`;
    return `“${r.title}” is in the Library.`;
  }
  if (r.already) return ALREADY_ON_MAC;
  if (r.code === 'canceled') return null;
  const why = ((r.code && FAILURES[r.code]) || r.message || 'The copy failed.').replaceAll('{kind}', kind);
  return `“${r.title}”: ${why}`;
}

export const ALREADY_ON_MAC = 'Already on this Mac';

/** Time left at `bps` bytes a second (ADR-091), or null while the pace is unknown or nothing is left. */
export function etaText(done: number, total: number, bps: number): string | null {
  if (!(bps > 0) || !(total > done)) return null;
  const s = (total - done) / bps;
  if (s < 60) return 'Less than a minute left';
  if (s < 3600) {
    const m = Math.ceil(s / 60);
    return `About ${m} minute${m === 1 ? '' : 's'} left`;
  }
  const h = Math.round(s / 3600);
  return `About ${h} hour${h === 1 ? '' : 's'} left`;
}

/** One line for an item another device copies with this Mac (ADR-091). */
export function servedText(t: LinkServed, p: { done_bytes?: number; total_bytes?: number; bps: number } | null = null): string {
  const who = t.from || 'another device';
  let line = t.dir === 'receiving' ? `Receiving “${t.title}” from ${who}` : `${who[0].toUpperCase()}${who.slice(1)} is copying “${t.title}”`;
  const done = p?.done_bytes ?? t.done_bytes;
  const total = p?.total_bytes ?? t.total_bytes;
  if (done !== undefined && total !== undefined && total > 0) line += ` · ${formatBytes(done)} of ${formatBytes(total)}`;
  const eta = p && done !== undefined && total !== undefined ? etaText(done, total, p.bps) : null;
  if (eta) line += ` · ${eta}`;
  return line;
}

/** The phone poster `link_projects` fetched, through the app's sc: scheme. */
export function linkPosterUrl(device: string, p: LinkProject, ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent): string | null {
  return p.poster ? `${scUrl('linkposter', ua)}/${encodeURIComponent(device)}/${encodeURIComponent(p.id)}.jpg?v=${p.poster.sha256.slice(0, 12)}` : null;
}

export const isListing = <T>(v: unknown): v is LinkListing<T> =>
  typeof v === 'object' && v !== null && Array.isArray((v as { items?: unknown }).items);
