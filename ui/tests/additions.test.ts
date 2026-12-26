import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NS, isMusic, joinedAt, soundName, soundTracks, trackLabel, type DocUpdate, type EditorState, type EditorTrack } from '../src/lib/editor.ts';
import { newLayer, pictureSize, placed } from '../src/lib/pictures.ts';
import { cuts, transitionName, transitionTitle } from '../src/lib/transitions.ts';
import { forFormat, type ExportEstimate } from '../src/lib/exporting.ts';
import { mockInvoke } from '../src/lib/mock.ts';

const call = <T>(action: string, args: Record<string, unknown> = {}) => mockInvoke<T>('editor', { action, ...args });
const state = () => call<EditorState>('state');
const edit = (op: Record<string, unknown>) => call<DocUpdate>('edit', { op });
const near = (a: number, b: number) => assert.ok(Math.abs(a - b) < 1e-9, `${a} is ${b}`);

test('a picture keeps its shape and its place in a corner', () => {
  const p = { px: { w: 800, h: 400 }, size_norm: 0.5 };
  const wide = { w: 1920, h: 1080 };
  assert.deepEqual(pictureSize(p, wide), { w: 540, h: 270 });
  assert.deepEqual(pictureSize({ ...p, px: { w: 400, h: 800 } }, { w: 1080, h: 1920 }), { w: 270, h: 540 });
  assert.deepEqual(placed(p, wide, { x: 0, y: 0 }), { x: 0.5, y: 0.5 });
  const corner = placed(p, wide, { x: 1, y: -1 });
  near(corner.x * 1920 + 270, 1920 - 1080 * 0.04);
  near(corner.y * 1080 - 135, 1080 * 0.04);
  assert.equal(newLayer([{ layer: 2 }, { layer: 5 }], 1), 6);
  assert.equal(newLayer([{ layer: 2 }, { layer: 5 }], -1), 1);
  assert.equal(newLayer([], 1), 0);
});

test('sounds are called by their file, and voice-overs are counted without them', () => {
  const tracks: EditorTrack[] = [
    { id: 'mic', kind: 'mic' },
    { id: 'music-1', kind: 'music', name: 'Morning Walk' },
    { id: 'music-2', kind: 'music' },
    { id: 'voice-1', kind: 'voice_over', name: null },
    { id: 'voice-2', kind: 'voice_over', name: 'Weekly update' },
    { id: 'voice-3', kind: 'voice_over' },
  ];
  assert.deepEqual(tracks.slice(1).map((t) => soundName(tracks, t.id)), ['Morning Walk', 'Music', 'Voice-over 1', 'Weekly update', 'Voice-over 2']);
  assert.equal(trackLabel(tracks[1], tracks), 'Morning Walk');
  const sound = { id: 's', track_id: 'music-1', start_tl_ns: 0, src_in_ns: 0, src_out_ns: NS };
  assert.ok(isMusic(tracks, sound));
  assert.ok(!isMusic(tracks, { ...sound, track_id: 'voice-1' }));
  assert.deepEqual(soundTracks(tracks, [sound]).map((t) => t.id), ['music-1']);
});

test('a clip knows which joined recording it plays', () => {
  const joined = [
    { start_rec_ns: 10, title: 'B' },
    { start_rec_ns: 20, title: 'C' },
  ];
  assert.deepEqual([0, 10, 19, 25].map((t) => joinedAt(joined, t)?.title ?? null), [null, 'B', 'B', 'C']);
});

test('transitions go between clips and are set and taken off', async () => {
  const before = (await state()).doc.edl.clips;
  assert.deepEqual(cuts(before).map((c) => c.id), ['c2', 'c3']);
  const gap = [before[0], { ...before[1], hidden: true }, before[2]];
  assert.deepEqual(cuts(gap), [], 'not beside a gap');
  const on = await edit({ op: 'set_transition', ids: ['c2', 'c3'], transition: { kind: 'dissolve', len_ns: NS / 2 } });
  assert.deepEqual(on.doc!.edl.clips.map((c) => c.transition?.kind ?? null), [null, 'dissolve', 'dissolve']);
  const off = await edit({ op: 'set_transition', ids: ['c2', 'c3'], transition: null });
  assert.ok(off.doc!.edl.clips.every((c) => !c.transition));
  assert.equal(transitionTitle({ kind: 'black', len_ns: NS }), 'Fade Through Black, 1.0 s');
  assert.equal(transitionName('page_curl'), 'Other');
});

test('music added at the playhead repeats to the end', async () => {
  await call('seek', { tl_ns: 5 * NS });
  const r = await call<{ item: { sound: string } }>('add_music');
  let s = await state();
  const music = s.doc.sounds!.find((x) => x.id === r.item.sound)!;
  assert.equal(music.start_tl_ns, 5 * NS);
  assert.equal(soundName(s.tracks, music.track_id), 'Morning Walk');
  await edit({ op: 'repeat_sound', id: music.id });
  s = await state();
  const last = s.doc.sounds!.at(-1)!;
  assert.equal(last.start_tl_ns + last.src_out_ns - last.src_in_ns, 57 * NS);
});

test('another recording joins at the end, or only its sound over the video', async () => {
  const lib = await mockInvoke<{ items: { dir: string; title: string }[] }>('app', { action: 'library' });
  const from = lib.items.find((i) => i.title === 'Q4 roadmap walkthrough')!;
  await call('add_recording', { project_dir: from.dir, part: 'all', at_tl_ns: 57 * NS });
  let s = await state();
  assert.deepEqual(s.joined, [{ start_rec_ns: 75 * NS, title: from.title }]);
  assert.equal(joinedAt(s.joined!, s.doc.edl.clips.at(-1)!.src_in_rec_ns)?.title, from.title);
  const clips = s.doc.edl.clips.length;
  await call('add_recording', { project_dir: from.dir, part: 'sound', at_tl_ns: 0 });
  s = await state();
  assert.equal(s.doc.edl.clips.length, clips);
  assert.equal(s.doc.sounds!.at(-1)!.start_tl_ns, 0);
  await assert.rejects(async () => call('add_recording', { project_dir: '/nowhere.sc', part: 'all', at_tl_ns: 0 }));
});

test('separate files are off at first and listed when they are on', async () => {
  const st = forFormat('mp4');
  assert.equal(st.separate, false);
  const one = await call<ExportEstimate>('export_estimate', { settings: st });
  assert.equal(one.files, undefined);
  const many = await call<ExportEstimate>('export_estimate', { settings: { ...st, separate: true } });
  assert.ok(many.files!.includes('Microphone.wav'));
  assert.ok(!many.file.endsWith('.mp4'), 'a folder');
});

test('the guides leave the middle of the video free', async () => {
  const apps = (await state()).social!;
  assert.deepEqual(apps.map((a) => a.id), ['tiktok', 'reels', 'shorts']);
  for (const a of apps) assert.ok(!a.covered.some((r) => r.x < 0.5 && 0.5 < r.x + r.w && r.y < 0.5 && 0.5 < r.y + r.h), a.name);
});
