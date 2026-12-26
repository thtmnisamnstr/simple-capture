import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NS, dragSound, voiceTracks, keptTakeText, mainOverlay, overlayAt, takeIds, takeLabel, trackLabel, type Clip, type Doc, type EditorTrack, type EditorState } from '../src/lib/editor.ts';
import { mockInvoke, mockKeepNextTake } from '../src/lib/mock.ts';
import type { CameraKey } from '../src/lib/types.ts';

const key = { t_rec_ns: 0 } as CameraKey;
const clip = (id: string, a: number, b: number, extra: Partial<Clip> = {}): Clip => ({
  id,
  src_in_rec_ns: a * NS,
  src_out_rec_ns: b * NS,
  speed: { num: 1, den: 1 },
  muted: false,
  ...extra,
});

const tracks: EditorTrack[] = [
  { id: 'screen-0', kind: 'screen' },
  { id: 'camera', kind: 'camera' },
  { id: 'mic', kind: 'mic' },
  { id: 'camera-2', kind: 'camera', take: 'camera-2' },
  { id: 'mic-2', kind: 'mic', take: 'camera-2' },
  { id: 'camera-3', kind: 'camera', take: 'camera-3' },
];

const doc = {
  edl: { clips: [clip('s', 0, 20)] },
  camera_edl: { clips: [clip('a', 0, 5), clip('t', 0, 6, { source: 'camera-2' }), clip('g', 0, 2, { hidden: true }), clip('b', 13, 20)] },
  text: [],
  camera_layout: {
    overlays: [
      { id: 'camera-2', track_id: 'camera-2', keyframes: [key] },
      { id: 'cam0', track_id: 'camera', keyframes: [key] },
    ],
  },
  audio_mix: {},
  output: {} as Doc['output'],
} as Doc;

test('takes are numbered in the order they were added and name their microphones', () => {
  assert.deepEqual(takeIds(tracks), ['camera-2', 'camera-3']);
  assert.equal(takeLabel(tracks, 'camera-3'), 'Take 2');
  assert.equal(trackLabel(tracks[4], tracks), 'Take 1 microphone');
  assert.equal(trackLabel(tracks[2], tracks), 'Microphone');
});

test('the overlay at the playhead is the take that plays there', () => {
  assert.equal(mainOverlay(doc, tracks)?.id, 'cam0', 'not the take, even listed first');
  assert.equal(overlayAt(doc, tracks, 2 * NS)?.id, 'cam0');
  assert.equal(overlayAt(doc, tracks, 7 * NS)?.id, 'camera-2');
  assert.equal(overlayAt(doc, tracks, 12 * NS)?.id, 'cam0', 'a gap falls back to the recording camera');
  assert.equal(overlayAt(doc, tracks, 2 * NS, 'camera-2')?.id, 'camera-2', 'the renderer knows best');
});

test('the mock records a take onto the camera lane', async () => {
  await assert.rejects(mockInvoke('editor', { action: 'take_roll' }));
  const started = await mockInvoke<{ at_tl_ns: number }>('editor', { action: 'take_start', camera: 'cam', mic: '' });
  await assert.rejects(mockInvoke('editor', { action: 'take_start' }), /already/);
  await mockInvoke('editor', { action: 'take_roll', sound: false });
  const s = await mockInvoke<EditorState>('editor', { action: 'take_stop' });
  await mockInvoke('editor', { action: 'pause' });
  assert.deepEqual(takeIds(s.tracks), ['camera-2']);
  const shown = s.doc.camera_edl?.clips.filter((c) => !c.hidden) ?? [];
  assert.equal(shown.length, 1);
  assert.equal(shown[0].source, 'camera-2');
  const at = s.doc.camera_edl!.clips.filter((c) => c.hidden).reduce((n, c) => n + c.src_out_rec_ns - c.src_in_rec_ns, 0);
  assert.equal(at, started.at_tl_ns);
  assert.ok(s.doc.camera_layout.overlays.some((o) => o.track_id === 'camera-2'));
});

test('a take that could not be added waits and can be added or deleted', async () => {
  const state = () => mockInvoke<EditorState>('editor', { action: 'state' });
  const record = async () => {
    mockKeepNextTake();
    await mockInvoke('editor', { action: 'take_start' });
    await mockInvoke('editor', { action: 'take_roll' });
    await assert.rejects(mockInvoke('editor', { action: 'take_stop' }), /could not be added/);
  };
  await record();
  const kept = (await state()).kept_take!;
  assert.equal(kept.duration_ns, 4 * NS);
  const before = takeIds((await state()).tracks).length;
  const added = await mockInvoke<EditorState>('editor', { action: 'take_add' });
  assert.equal(takeIds(added.tracks).length, before + 1);
  assert.equal(added.kept_take, null);
  await record();
  assert.equal((await mockInvoke<EditorState>('editor', { action: 'take_delete' })).kept_take, null);
  assert.equal(takeIds((await state()).tracks).length, before + 1);
});

test('the kept take says where it was recorded, and how long it is once that is known', () => {
  assert.match(keptTakeText({ at_tl_ns: 12 * NS, duration_ns: 65 * NS }), /at 0:12\.0 \(1:05\.0 long\)/);
  assert.doesNotMatch(keptTakeText({ at_tl_ns: 0, duration_ns: null }), /long/);
});

test('a voice-over is recorded onto its own lane', async () => {
  const at = (await mockInvoke<{ at_tl_ns: number }>('editor', { action: 'take_voice', mic: '' })).at_tl_ns;
  await mockInvoke('editor', { action: 'take_roll', sound: false });
  const s = await mockInvoke<EditorState>('editor', { action: 'take_stop' });
  await mockInvoke('editor', { action: 'pause' });
  const sound = s.doc.sounds![0];
  assert.equal(sound.start_tl_ns, at);
  assert.deepEqual(voiceTracks(s.tracks, s.doc.sounds!).map((t) => trackLabel(t, s.tracks)), ['Voice-over']);
  assert.deepEqual(voiceTracks(s.tracks, []), []);
  assert.match(keptTakeText({ at_tl_ns: 0, duration_ns: null, voice: true }), /A voice-over recorded/);
});

test('dragging a voice-over moves it, and its ends stop at its file', () => {
  const it = { id: 'v', track_id: 'voice-1', start_tl_ns: 5 * NS, src_in_ns: NS, src_out_ns: 4 * NS };
  assert.deepEqual(dragSound(it, 6 * NS, 7 * NS, 10 * NS), { ...it, start_tl_ns: 7 * NS });
  assert.deepEqual(dragSound(it, 6 * NS, 6 * NS, 8 * NS), { ...it, start_tl_ns: 6 * NS, src_in_ns: 2 * NS });
  assert.deepEqual(dragSound(it, 6 * NS, 0, 8 * NS), { ...it, start_tl_ns: 4 * NS, src_in_ns: 0 });
  assert.deepEqual(dragSound(it, 6 * NS, 5 * NS, 99 * NS), { ...it, src_out_ns: 6 * NS });
});

test('the voice switches are kept in the project', async () => {
  await mockInvoke('editor', { action: 'sound_fix', even_loudness: true, less_noise: false });
  const s = await mockInvoke<EditorState>('editor', { action: 'state' });
  assert.deepEqual(s.doc.sound_fix, { even_loudness: true, less_noise: false });
});
