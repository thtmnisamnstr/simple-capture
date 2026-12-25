import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  REMOTE_SWITCH,
  ADD_FROM_FOLDER,
  ALREADY_ON_MAC,
  COPY_WITH_PHONE,
  COPY_HERE,
  ENTER_CODE,
  KEEP_SHARING,
  PHONE_ENTER_CODE,
  SEND_CODE,
  LOCAL_NETWORK_DENIED,
  PAIR_DEVICE,
  SHARE_SWITCH,
  SEND_TO_PHONE,
  SEND_VIDEO,
  SHARE,
  openedText,
  addFromFolder,
  appApi,
  clickSelect,
  countdown,
  deviceKind,
  etaText,
  folderName,
  isEditable,
  keyTargets,
  linkApi,
  linkPosterUrl,
  listingErrorText,
  pairAskTitle,
  PAIR_ASK_BODY,
  resultText,
  servedText,
  sortItems,
  type Library,
  type LibraryItem,
  type LinkExport,
  type LinkListing,
  type LinkProject,
  type LinkResult,
  type LinkServed,
  type LinkState,
  SHARING_NOTE,
  LOCAL_NETWORK_WHY,
  sharingNoteDue,
  sharingNoteSeen,
} from '../src/lib/appinfo.ts';
import { busListen } from '../src/lib/bus.ts';
import { mockInvoke } from '../src/lib/mock.ts';

const item = (dir: string, created: string, mins: number, mb: number, title = dir): LibraryItem => ({
  dir,
  title,
  created_at: created,
  state: 'finalized',
  duration_ns: mins * 60e9,
  edited_ns: 0,
  bytes: mb * 1e6,
  has_camera: false,
  modified_s: 0,
});

const items = [
  item('a', '2026-11-19T09:00:00Z', 1, 300, 'Demo 10'),
  item('b', '2026-11-21T09:00:00Z', 5, 100, 'demo 2'),
  item('c', '2026-11-20T09:00:00Z', 3, 200, 'Alpha'),
];

test('library sorts by date, length, size and name', () => {
  const order = (by: Parameters<typeof sortItems>[1]) => sortItems(items, by).map((i) => i.dir).join('');
  assert.equal(order('newest'), 'bca');
  assert.equal(order('oldest'), 'acb');
  assert.equal(order('longest'), 'bca');
  assert.equal(order('largest'), 'acb');
  assert.equal(order('name'), 'cba');
  assert.equal(items.map((i) => i.dir).join(''), 'abc', 'sorting copies');
});

test('library selection: click, command-click and shift-click', () => {
  const order = ['a', 'b', 'c', 'd', 'e'];
  const none = { toggle: false, extend: false };
  let r = clickSelect(order, [], null, 'b', none);
  assert.deepEqual(r, { selected: ['b'], anchor: 'b' });
  r = clickSelect(order, r.selected, r.anchor, 'd', { toggle: false, extend: true });
  assert.deepEqual(r.selected, ['b', 'c', 'd']);
  assert.equal(r.anchor, 'b');
  r = clickSelect(order, r.selected, r.anchor, 'a', { toggle: false, extend: true });
  assert.deepEqual(r.selected, ['a', 'b']);
  r = clickSelect(order, r.selected, r.anchor, 'e', { toggle: true, extend: false });
  assert.deepEqual(r, { selected: ['a', 'b', 'e'], anchor: 'e' });
  r = clickSelect(order, r.selected, r.anchor, 'a', { toggle: true, extend: false });
  assert.deepEqual(r.selected, ['b', 'e']);
  r = clickSelect(order, r.selected, 'gone', 'c', { toggle: false, extend: true });
  assert.deepEqual(r, { selected: ['c'], anchor: 'c' });
});

test('an unreadable recording is listed but can only be shown or trashed', async () => {
  const lib = await mockInvoke<Library>('app', { action: 'library' });
  const bad = lib.items.find((i) => i.unreadable);
  assert.ok(bad, 'the mock library has an unreadable recording');
  assert.equal(isEditable(bad), false);
  assert.equal(isEditable({ ...bad, unreadable: undefined, state: 'finalized' }), true);
  assert.equal(isEditable(item('r', '2026-11-19T09:00:00Z', 1, 1)), true);
  assert.equal(isEditable({ ...item('r', '2026-11-19T09:00:00Z', 1, 1), state: 'recording' }), false);
});

test('the Library footer has an "Add from folder…" button that adds the picked recording', async () => {
  const src = readFileSync(new URL('../src/routes/Library.svelte', import.meta.url), 'utf8');
  const button = src.match(/<footer>\s*\{#if !chosen\.length\}\s*<button[^>]*onclick=\{addFolder\}>\{ADD_FROM_FOLDER\}<\/button>/);
  assert.ok(button, 'the footer starts with the button while nothing is selected');
  assert.ok(!/disabled=\{[^}]*current/.test(button![0]), 'it does not need a selection');
  assert.equal(ADD_FROM_FOLDER, 'Add from folder…');
  const before = (await mockInvoke<Library>('app', { action: 'library' })).items.length;
  const dir = await addFromFolder();
  assert.ok(dir?.endsWith('/2026-11-30 09.05.07 From the phone.sc'));
  const after = await mockInvoke<Library>('app', { action: 'library' });
  assert.equal(after.items.length, before + 1);
  assert.ok(after.items.some((i) => i.dir === dir));
  await assert.rejects(addFromFolder(), /Already on this Mac/);
});

/** The next `link-changed` whose state passes `ok`. */
function linkState(ok: (s: LinkState) => boolean): Promise<LinkState> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => (off(), reject(new Error('no matching link-changed'))), 5000);
    const off = busListen('link-changed', (v) => {
      const s = v as LinkState;
      if (!ok(s)) return;
      clearTimeout(timer);
      off();
      resolve(s);
    });
  });
}

const finished = (op: string) => (s: LinkState) => !s.transfer && s.result?.op === op;

test('the countdown and device kinds', () => {
  assert.equal(countdown(120), '2:00');
  assert.equal(countdown(59.2), '1:00');
  assert.equal(countdown(-3), '0:00');
  assert.equal(deviceKind('iPad'), 'iPad');
  assert.equal(deviceKind('iPhone'), 'iPhone');
  assert.equal(deviceKind(undefined), 'iPhone');
  assert.equal(deviceKind('Mac14,2'), 'Mac');
  assert.equal(deviceKind('MacBookPro18,3'), 'Mac');
  assert.equal(deviceKind('', 'mac'), 'Mac');
  assert.equal(deviceKind('iPad13,1', 'phone'), 'iPad');
});

test('copy results read as the plan words them', () => {
  const dev = [{ id: 'd', name: 'Pad', model: 'iPad', online: true }];
  const r = (x: Partial<LinkResult>): LinkResult => ({ op: 'push', ok: true, device: 'd', title: 'Take', ...x });
  assert.equal(resultText(r({})), 'Sent');
  assert.equal(resultText(r({ already: true })), 'Already on your iPhone');
  assert.equal(resultText(r({ already: true }), dev), 'Already on your iPad');
  assert.equal(resultText(r({ op: 'pull', ok: false, already: true })), ALREADY_ON_MAC);
  assert.equal(resultText(r({ op: 'pull' })), '“Take” is in the Library.');
  assert.equal(resultText(r({ op: 'pull', ok: false, code: 'canceled' })), null);
  assert.match(resultText(r({ op: 'pull', ok: false, code: 'offline' }))!, /not on this network/);
  const mac = [{ id: 'm', name: 'Studio Mac', model: 'Mac14,2', role: 'mac', online: true }];
  assert.equal(resultText(r({ device: 'm', already: true }), mac), 'Already on your Mac');
  assert.equal(resultText(r({ op: 'pull', ok: false, device: 'm', code: 'offline' }), mac), '“Take”: The Mac is not on this network. Open simple-capture on it with Your Devices on.');
  // ADR-082: a busy device is not "another copy is running" on this Mac.
  assert.equal(resultText(r({ op: 'pull', ok: false, device: 'm', code: 'busy' }), mac), '“Take”: The Mac is busy with another copy. Try again in a moment.');
  assert.equal(listingErrorText({ code: 'busy', message: 'too many devices are connected' }, mac, 'm'), 'The Mac is busy with another copy. Try again in a moment.');
  assert.equal(listingErrorText({ code: 'odd', message: 'it broke' }, mac, 'm'), 'it broke');
  assert.match(listingErrorText({ code: 'offline', message: 'x' }, [], 'p'), /^The iPhone is not on this network/);
  assert.equal(pairAskTitle('Ada’s iPhone'), 'Pair with “Ada’s iPhone”?');
  assert.equal(PAIR_ASK_BODY, 'Pair only with your own devices. A paired device can copy projects and videos to and from this Mac.');
  const got = (x: Partial<LinkResult>): LinkResult => r({ op: 'receive', from: 'Studio Mac', ...x });
  assert.equal(resultText(got({ kind: 'project' })), 'Received “Take” from Studio Mac. It is in the Library.');
  assert.equal(resultText(got({ kind: 'project', already: true })), '“Take” from Studio Mac is already on this Mac.');
  assert.equal(resultText(got({ kind: 'project', replaced: true })), '“Take” was updated from Studio Mac. The version it replaced is in the Trash.');
  assert.equal(resultText(got({ kind: 'project', replaced: true, already: true })), '“Take” from Studio Mac is already on this Mac.');
  assert.equal(resultText(got({ kind: 'project', kept: 'changed' })), '“Take” from Studio Mac was added as a copy, because the one on this Mac has changed since it was sent.');
  assert.equal(resultText(got({ kind: 'project', kept: 'gone' })), 'Received “Take” from Studio Mac. It is in the Library.');
  assert.equal(resultText(got({ kind: 'export', name: 'Clip.mov' })), 'Received “Clip.mov” from Studio Mac. It is in the simple-capture folder.');
  assert.equal(resultText(got({ kind: 'export', name: 'Clip.mov', already: true })), '“Clip.mov” from Studio Mac is already in the simple-capture folder.');
  assert.equal(resultText(r({ op: 'pull_export', name: 'Demo.mp4' })), 'Copied “Demo.mp4” to the simple-capture folder.');
  assert.equal(resultText(r({ op: 'pull_export', name: 'Demo.mp4', already: true })), '“Demo.mp4” is already in the simple-capture folder.');
  assert.equal(resultText(got({ kind: 'project', ok: false, message: 'missing files' })), '“Take” from Studio Mac couldn’t be taken: missing files');
  const p = { id: 'x/y', poster: { bytes: 1, sha256: 'abcdef0123456789' } } as LinkProject;
  assert.equal(linkPosterUrl('dev', p, 'Macintosh'), 'sc://linkposter/dev/x%2Fy.jpg?v=abcdef012345');
  assert.equal(linkPosterUrl('dev', { ...p, poster: null }, 'Macintosh'), null);
});

test('time left reads in plain words from the pace, and served copies say who and how far (ADR-091)', () => {
  assert.equal(etaText(0, 100, 0), null, 'no pace yet');
  assert.equal(etaText(100, 100, 50), null, 'nothing left');
  assert.equal(etaText(0, 1_000, 100), 'Less than a minute left');
  assert.equal(etaText(0, 60_000, 1_000), 'About 1 minute left');
  assert.equal(etaText(0, 61_000, 1_000), 'About 2 minutes left');
  assert.equal(etaText(0, 7_200_000, 1_000), 'About 2 hours left');
  const t: LinkServed = { id: 'push:1', dir: 'receiving', kind: 'project', title: 'Walk', from: 'Ada’s iPhone', done_bytes: 0, total_bytes: 1_000_000 };
  assert.equal(servedText(t), 'Receiving “Walk” from Ada’s iPhone · 0 B of 1.0 MB');
  assert.equal(servedText(t, { done_bytes: 250_000, total_bytes: 1_000_000, bps: 5_000 }), 'Receiving “Walk” from Ada’s iPhone · 250 KB of 1.0 MB · About 3 minutes left');
  assert.equal(servedText({ ...t, dir: 'sending', from: null, done_bytes: undefined }), 'Another device is copying “Walk”');
  assert.equal(servedText({ ...t, dir: 'sending', kind: 'export', title: 'Demo.mp4' }), 'Ada’s iPhone is copying “Demo.mp4” · 0 B of 1.0 MB');
});

test('the Library offers the link on the Mac only, and the sheet never opens System Settings', () => {
  const lib = readFileSync(new URL('../src/routes/Library.svelte', import.meta.url), 'utf8');
  assert.match(lib, /\{#if mac\}<button[^\n]*\{COPY_WITH_PHONE\}<\/button>\{\/if\}/);
  assert.match(lib, /\{#if mac\}<button[^\n]*\{SEND_TO_PHONE\}<\/button>\{\/if\}/);
  assert.match(lib, /const mac = hostOs\(\) === 'macos'/);
  assert.equal(COPY_WITH_PHONE, 'Your Devices…');
  assert.equal(SEND_TO_PHONE, 'Send to Device…');
  assert.equal(SHARE_SWITCH, 'Let Other Devices Copy with This Mac');
  assert.equal(KEEP_SHARING, 'Keep sharing while simple-capture is open');
  assert.equal(COPY_HERE, 'Copy Here');
  assert.equal(SEND_CODE, 'Send Code with AirDrop…');
  assert.equal(PHONE_ENTER_CODE, 'Settings › Your Devices › Enter a Code');
  assert.equal(PAIR_DEVICE, 'Show a Code…');
  assert.equal(ENTER_CODE, 'Enter a Code…');
  const sheet = readFileSync(new URL('../src/components/library/LinkSheet.svelte', import.meta.url), 'utf8');
  for (const banned of ['qrPath', '<svg', '.rows', 'QR']) {
    assert.ok(!sheet.includes(banned), `no QR code in the sheet (${banned})`);
  }
  for (const want of ['LOCAL_NETWORK_DENIED', 'countdown(', 'ALREADY_ON_MAC', 'SEND_VIDEO', 'PAUSED', 'linkApi.pull(', 'linkApi.pullExport(', 'linkApi.pushProject(', 'linkApi.pushVideo(', 'linkApi.saveExport(', 'linkApi.serve(', 'linkApi.pairEnter(', 'SHARE_SWITCH', 'Your devices', 'st.pairing.code', "'link-serve-progress'", 'servedText(', 'etaText(', 'OLD_PAIRING', 'current.pair_key === false']) {
    assert.ok(sheet.includes(want), `the sheet uses ${want}`);
  }
  for (const banned of ['openPermissionSettings', 'open_permission_settings', 'set_focus', 'setFocus', 'x-apple.systempreferences']) {
    assert.ok(!sheet.includes(banned), `the sheet never uses ${banned}`);
  }
  assert.match(LOCAL_NETWORK_DENIED, /Privacy & Security > Local Network/);
  assert.equal(SEND_VIDEO, 'Send a video…');
});

test('mock link: pair, pull a project into the Library, fetch a video, send both ways', async () => {
  await linkApi.forget('a1b2c3d4e5f60718293a4b5c6d7e8f90');
  let s = await linkApi.open();
  assert.equal(s.available, true);
  assert.equal(s.browse, 'ready');
  assert.deepEqual(s.devices, []);

  const qr = linkState((x) => !!x.pairing);
  await linkApi.pairBegin();
  const pairing = (await qr).pairing!;
  assert.equal(pairing.expires_s, 120);
  assert.equal('rows' in pairing, false, 'no QR code');
  assert.equal(pairing.mode, 'show');
  assert.match(pairing.code ?? '', /^[0-9A-HJKMNP-TV-Z]{5}-[0-9A-HJKMNP-TV-Z]{5}$/);
  s = await linkState((x) => !x.pairing && (x.devices ?? []).length === 1);
  const phone = s.devices![0];
  assert.equal(phone.online, true);

  const projects = (await linkApi.projects(phone.id)) as LinkListing<LinkProject>;
  const take = projects.items[0];
  assert.equal(take.on_mac, null);
  const before = (await mockInvoke<Library>('app', { action: 'library' })).items.length;
  const pulled = linkState(finished('pull'));
  const progress = new Promise((resolve) => {
    const off = busListen('link-progress', (v) => (off(), resolve(v)));
  });
  const changed = new Promise((resolve) => {
    const off = busListen('library-changed', (v) => (off(), resolve(v)));
  });
  await linkApi.pull(phone.id, take.id);
  await assert.rejects(linkApi.pull(phone.id, projects.items[1].id), /Another copy/);
  await progress;
  await changed;
  const r = (await pulled).result!;
  assert.equal(r.ok, true);
  assert.equal(resultText(r), `“${take.title}” is in the Library.`);
  const lib = await mockInvoke<Library>('app', { action: 'library' });
  assert.equal(lib.items.length, before + 1);
  assert.ok(lib.items.some((i) => i.dir === r.dir));
  const again = (await linkApi.projects(phone.id)) as LinkListing<LinkProject>;
  assert.equal(again.items[0].on_mac, 'same');
  await assert.rejects(linkApi.pull(phone.id, take.id), /Already on this Mac/);

  const videos = (await linkApi.exports(phone.id)) as LinkListing<LinkExport>;
  const clip = videos.items[0];
  const fetched = linkState(finished('pull_export'));
  await linkApi.pullExport(phone.id, clip.id);
  const got = (await fetched).result!;
  assert.equal(got.ok, true);
  assert.equal(got.name, clip.name);
  const saved = await linkApi.saveExport(got.path!);
  assert.equal(saved?.path, `/Users/me/Movies/simple-capture/${clip.name}`);

  const mine = lib.items.find((i) => i.title === 'Q4 roadmap walkthrough')!;
  for (const want of ['Sent', 'Already on your iPhone']) {
    const sent = linkState(finished('push'));
    await linkApi.pushProject(phone.id, folderName(mine.dir));
    assert.equal(resultText((await sent).result!, s.devices), want);
  }
  const video = linkState(finished('push'));
  const picked = await linkApi.pushVideo(phone.id);
  assert.ok(picked?.path.endsWith('.mp4'));
  const v = (await video).result!;
  assert.equal(v.kind, 'export');
  assert.equal(resultText(v), 'Sent');

  const canceled = linkState(finished('pull_export'));
  await linkApi.pullExport(phone.id, clip.id);
  await linkApi.cancel();
  assert.equal(resultText((await canceled).result!), null);
  await linkApi.close();
});

test('mock link: share this Mac, pair another Mac by typing its code', async () => {
  let s = await linkApi.open();
  assert.deepEqual([s.sharing!.on, s.sharing!.keep], [true, true], 'kept sharing by default (ADR-081)');
  await linkApi.serve(false);
  s = await linkApi.open();
  assert.deepEqual(
    s.sharing,
    { on: false, active: false, port: null, peer: null, error: null, keep: false, remote: true, remote_connected: false, transfers: [] },
    'the switch turns both off; remote control stays as chosen',
  );

  const connected = linkState((x) => !!x.sharing?.peer);
  await linkApi.serve(true);
  s = await connected;
  assert.equal(s.sharing!.active, true);
  assert.equal(s.sharing!.peer!.name, 'My iPhone');
  assert.equal(s.result!.op, 'receive');
  assert.equal(resultText(s.result!, s.devices), 'Received “Beach.mp4” from My iPhone. It is in the simple-capture folder.');
  assert.ok(s.result!.path!.startsWith('/Users/me/Movies/simple-capture/'), 'a received video is in the Library folder');
  await linkApi.serve(false);
  assert.equal((await linkApi.open()).sharing!.active, false);

  const refused = linkState((x) => x.pair_error === 'bad_code');
  await linkApi.pairEnter('nope');
  await refused;
  const waiting = linkState((x) => x.pairing?.mode === 'enter');
  await linkApi.pairEnter('7kq4m x2d9p');
  assert.equal((await waiting).pairing!.expires_s, 120);
  s = await linkState((x) => !x.pairing && (x.devices ?? []).some((d) => d.role === 'mac'));
  const mac = s.devices!.find((d) => d.role === 'mac')!;
  assert.equal(deviceKind(mac.model, mac.role), 'Mac');
  const listed = (await linkApi.projects(mac.id)) as LinkListing<LinkProject>;
  assert.equal(listed.device, mac.id);
  await linkApi.forget(mac.id);
  await linkApi.close();
});

test('Share… (macOS only) opens the share menu for a recording or an exported file', async () => {
  const lib = readFileSync(new URL('../src/routes/Library.svelte', import.meta.url), 'utf8');
  assert.match(lib, /\{#if mac\}<button[^\n]*appApi\.shareProject\([^\n]*\{SHARE\}<\/button>\{\/if\}/);
  assert.match(lib, /onEvent\('library-opened'/);
  const ed = readFileSync(new URL('../src/routes/Editor.svelte', import.meta.url), 'utf8');
  assert.match(ed, /\{#if hostOs\(\) === 'macos'\}<button[^\n]*appApi\.shareFile\(toast!, 'editor'/);
  assert.equal(SHARE, 'Share…');
  const { shared } = await import('../src/lib/mock.ts');
  const first = (await appApi.library()).items[0];
  await appApi.shareProject(folderName(first.dir), 'library', { x: 10, y: 400 });
  await appApi.shareFile('/Users/me/Movies/Demo.mp4', 'editor', { x: 0, y: 0 });
  assert.deepEqual(shared.slice(-2), [folderName(first.dir), '/Users/me/Movies/Demo.mp4']);
  await assert.rejects(appApi.shareProject('nope.sc', 'library', { x: 1, y: 1 }), /no such recording/);
  assert.equal(openedText({ dir: '/x/a.sc' }), null);
  assert.equal(openedText({ path: '/Users/me/Downloads/Trip.sc', error: 'Already on this Mac' }), '“Trip” couldn’t be added: Already on this Mac');
  assert.equal(openedText({ path: 'C:\\Users\\me\\Trip.sc', error: 'No' }), '“Trip” couldn’t be added: No');
});

test('one vocabulary with the phone; codes travel by AirDrop; sharing can be kept (ADR-078)', async () => {
  const sheet = readFileSync(new URL('../src/components/library/LinkSheet.svelte', import.meta.url), 'utf8');
  const info = readFileSync(new URL('../src/lib/appinfo.ts', import.meta.url), 'utf8');
  for (const old of ['Copy to Mac', 'Copy from iPhone', 'Pair with a Mac', 'Pair a Mac', 'scan', 'Copy with iPhone or iPad']) {
    assert.ok(!sheet.includes(old) && !info.includes(old), `no "${old}"`);
  }
  for (const want of ['linkApi.shareCode(', 'linkApi.keep(', 'KEEP_SHARING', 'COPY_HERE', 'PHONE_ENTER_CODE', 'api.reveal(result!.path!)', 'maxlength="600"']) {
    assert.ok(sheet.includes(want), `the sheet uses ${want}`);
  }
  const lib = readFileSync(new URL('../src/routes/Library.svelte', import.meta.url), 'utf8');
  assert.match(lib, /onEvent\('link-show'/);
  assert.match(lib, /onEvent\('link-pair-ask'/, 'an opened .scpair file asks first (ADR-082)');
  assert.ok(lib.includes('pairAskTitle(') && lib.includes('PAIR_ASK_BODY'), 'in the Library confirm dialog');

  await linkApi.open();
  await assert.rejects(linkApi.shareCode({ x: 1, y: 1 }), /Show a code first/);
  const shown = linkState((x) => x.pairing?.mode === 'show');
  await linkApi.pairBegin();
  await shown;
  await linkApi.shareCode({ x: 10, y: 20 });
  await linkApi.pairCancel();

  let s = await linkApi.open();
  assert.equal(s.sharing!.keep, false, 'off once turned off');
  await linkApi.keep(true);
  s = await linkApi.open();
  assert.deepEqual([s.sharing!.on, s.sharing!.keep], [true, true]);
  await linkApi.close();
  await linkApi.serve(false);
  s = await linkApi.open();
  assert.deepEqual([s.sharing!.on, s.sharing!.keep], [false, false], 'turning sharing off also stops keeping it');
  await linkApi.close();
});

test('sharing is kept by default, explained once in the recorder and in Permissions (ADR-081)', async () => {
  const panel = readFileSync(new URL('../src/routes/Panel.svelte', import.meta.url), 'utf8');
  assert.match(panel, /hostOs\(\) === 'macos'\) sharingNoteDue\(\)/);
  assert.match(panel, /\{SHARING_NOTE\}/);
  const onboarding = readFileSync(new URL('../src/routes/Onboarding.svelte', import.meta.url), 'utf8');
  assert.match(onboarding, /\{#if hostOs\(\) === 'macos'\}\s*<p class="caption">\{LOCAL_NETWORK_WHY\}<\/p>/);
  for (const text of [SHARING_NOTE, LOCAL_NETWORK_WHY]) {
    assert.match(text, /Local Network/);
    assert.match(text, /Your Devices/);
    assert.ok(!/System Settings/.test(text), 'the note never sends anyone to System Settings');
  }

  const seen = new Map<string, string>();
  const store = { getItem: (k: string) => seen.get(k) ?? null, setItem: (k: string, v: string) => void seen.set(k, v) };
  await linkApi.keep(true);
  assert.equal(await sharingNoteDue(store), true, 'shown while sharing is kept');
  sharingNoteSeen(store);
  assert.equal(await sharingNoteDue(store), false, 'once');
  assert.equal(await sharingNoteDue(null), false, 'never without storage');
  await linkApi.serve(false);
  assert.equal(await sharingNoteDue(new Map() as unknown as typeof store), false, 'not when turned off');
  const status = await linkApi.status();
  assert.deepEqual([status.available, status.keep, status.on], [true, false, false]);
});

test('Handoff messages open Your Devices with the message in the sheet (ADR-081)', () => {
  const lib = readFileSync(new URL('../src/routes/Library.svelte', import.meta.url), 'utf8');
  assert.match(lib, /linkSheet = \{ send: null, notice: typeof v\.error === 'string' \? v\.error : null \}/);
  assert.match(lib, /<LinkSheet send=\{linkSheet\.send\} notice=\{linkSheet\.notice\}/);
  const sheet = readFileSync(new URL('../src/components/library/LinkSheet.svelte', import.meta.url), 'utf8');
  assert.match(sheet, /if \(notice\) error = notice;/);
  assert.match(sheet, /\{#if transfer\}/, 'a Handoff copy shows its progress in the sheet');
});

test('remote control: on by default, a switch in Your Devices, a Remote chip in the bar (ADR-085)', async () => {
  let s = await linkApi.open();
  assert.equal(s.sharing!.remote, true, 'on by default');
  assert.equal((await linkApi.status()).remote, true);
  await linkApi.remote(false);
  s = await linkApi.open();
  assert.equal(s.sharing!.remote, false);
  assert.equal((await linkApi.status()).remote_connected, false);
  await linkApi.remote(true);
  assert.equal((await linkApi.open()).sharing!.remote, true);
  await linkApi.close();
  assert.equal(REMOTE_SWITCH, 'Let paired devices control recording');
  const sheet = readFileSync(new URL('../src/components/library/LinkSheet.svelte', import.meta.url), 'utf8');
  assert.match(sheet, /linkApi\.remote\(/);
  assert.match(sheet, /\{REMOTE_SWITCH\}/);
  const bar = readFileSync(new URL('../src/routes/Bar.svelte', import.meta.url), 'utf8');
  assert.match(bar, /onEvent\('remote-peer'/, 'the chip follows the helper');
  assert.match(bar, /remote_connected/, 'and starts from the link status');
  assert.match(bar, />Remote<\/span>/);
});

test('a key acts on the recording Tab reached, else on the selected ones', () => {
  const dirs = (list: LibraryItem[]) => list.map((i) => i.dir);
  assert.deepEqual(dirs(keyTargets(items, ['b', 'c'])), dirs(items.filter((i) => ['b', 'c'].includes(i.dir))));
  assert.deepEqual(dirs(keyTargets(items, ['b'], 'c')), ['c']);
  assert.deepEqual(dirs(keyTargets(items, ['b', 'c'], 'c')).sort(), ['b', 'c'], 'one of the selected ones: all of them');
  assert.deepEqual(keyTargets(items, []), []);
  assert.deepEqual(keyTargets(items, [], 'gone'), []);
});
