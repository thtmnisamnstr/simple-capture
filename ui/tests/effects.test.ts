import { test } from 'node:test';
import assert from 'node:assert/strict';
import math from './effects_math.json' with { type: 'json' };
import {
  NS, clipRec, clipTl, findStickers, locate, newSpan, newZoom, onTimeline, pictureMap, recSpan, recToTl, soundKind, starts, tlLen, trimmedTo,
  type Clip, type EditorFrame, type EditorTrack,
} from '../src/lib/editor.ts';
import {
  RAMPS, WHOLE, addPoint, cropChanges, cropOf, croppedSize, dragCrop, fitted, flipped, lookName, lookWith, movePoint, newCutout, cutoutName, rampDone, rampMean,
  rampTime, removePoint, sameRamp, shapedRect, turnedOnce, type Crop,
} from '../src/lib/effects.ts';
import { MOVES, keyNear, poseAt, withKey, type MotionKey } from '../src/lib/motion.ts';
import { across, boundsOf, leanOf, mapOf, onPicture, pictureBox, usable, type PictureMap } from '../src/lib/placed.ts';

const near = (a: number, b: number, by = 1e-9, what = '') => assert.ok(Math.abs(a - b) <= by, `${what} ${a} is ${b}`);
const nearRect = (a: object, b: object, by = 1e-9) => {
  for (const [k, v] of Object.entries(b)) near((a as Record<string, number>)[k], v as number, by, k);
};

test("a clip's moments are the engine's, forwards, backwards and along a ramp", () => {
  for (const c of math.clips) {
    const clip = c.clip as Clip;
    assert.equal(tlLen(clip), c.tl_len);
    for (const [t, rec] of c.rec_at) near(clipRec(clip, t), rec, 1, `rec at ${t}`);
    for (const [rec, t] of c.tl_at) near(clipTl(clip, rec), t, 1, `tl at ${rec}`);
  }
});

test("a straightened picture shows what the engine shows, and a moving item is where it is", () => {
  for (const c of math.crops) {
    nearRect(fitted(c.crop, c.size), c.fitted);
    assert.deepEqual(croppedSize(c.crop, c.size), c.shown);
  }
  for (const [t, p] of math.moves.at as [number, { center_norm: object }][]) {
    const { center_norm, ...rest } = p;
    const got = poseAt(math.moves.keys as MotionKey[], t)!;
    nearRect(got.center_norm, center_norm);
    nearRect(got, rest);
  }
  assert.equal(poseAt([], 0), null);
});

test('a ramp plays all of its source, and its points stay in order', () => {
  for (const r of RAMPS) {
    for (let i = 0; i <= 100; i++) near(rampTime(r, rampDone(r, i / 100)), i / 100, 1e-9, r.id);
    assert.equal(rampDone(r, 1), 1);
  }
  const r = { points: [{ at: 0, speed: 1 }, { at: 1, speed: 3 }] };
  assert.equal(rampMean(r), 2);
  const three = addPoint(r, 0.5, 2)!;
  assert.equal(three.index, 1);
  assert.equal(addPoint(three.ramp, 0.505, 2), null, 'too close to another');
  assert.deepEqual(movePoint(three.ramp, 1, 5, 99).points[1], { at: 0.98, speed: 10 });
  assert.equal(movePoint(three.ramp, 0, 0.4, 1).points[0].at, 0, 'the first stays');
  assert.ok(sameRamp(removePoint(three.ramp, 1), r));
  assert.equal(removePoint(r, 0), r);
});

const S = NS;
const plain = { speed: { num: 1, den: 1 }, muted: false };
const back: Clip = { id: 'b', src_in_rec_ns: 10 * S, src_out_rec_ns: 20 * S, ...plain, reversed: true };

test('what lies on a clip played backwards runs backwards too', () => {
  const clips = [{ id: 'a', src_in_rec_ns: 0, src_out_rec_ns: 5 * S, ...plain }, back];
  const st = starts(clips);
  assert.equal(locate(clips, st, 5 * S)!.rec_ns, 20 * S - 1);
  assert.deepEqual(recToTl(clips, st, 12 * S), [13 * S]);
  assert.deepEqual(onTimeline(clips, { start_rec_ns: 11 * S, end_rec_ns: 13 * S }), [[12 * S, 14 * S]]);
  assert.deepEqual(recSpan(clips, 12 * S, 14 * S), [11 * S, 13 * S], 'and back again');
  assert.deepEqual(newSpan(15 * S, back), { start_rec_ns: 12 * S + 1, end_rec_ns: 15 * S + 1 });
  assert.deepEqual(newSpan(10 * S, back), { start_rec_ns: 10 * S, end_rec_ns: 10.1 * S });
  const z = newZoom('z', 15 * S, back, [])!;
  assert.deepEqual([z.start_rec_ns, z.end_rec_ns], [12 * S + 1, 15 * S + 1]);
});

test('dragging an edge takes from the side of the source that plays there', () => {
  assert.deepEqual(trimmedTo({ ...back, reversed: false }, 'start', 2 * S), { rec_ns: 12 * S, tl_len: 8 * S });
  assert.deepEqual(trimmedTo(back, 'start', 2 * S), { rec_ns: 18 * S, tl_len: 8 * S });
  assert.deepEqual(trimmedTo(back, 'end', -2 * S), { rec_ns: 12 * S, tl_len: 8 * S });
  assert.deepEqual(trimmedTo({ ...back, speed: { num: 2, den: 1 } }, 'end', -1 * S), { rec_ns: 12 * S, tl_len: 4 * S });
  assert.equal(trimmedTo(back, 'end', -99 * S).tl_len, 1e7, 'something is left');
});

const size = { w: 1920, h: 1080 };
const same = (a: Crop, b: Crop) => {
  nearRect(a.rect_norm, b.rect_norm);
  assert.deepEqual([a.quarter_turns, a.flip, a.angle_deg + 0], [b.quarter_turns, b.flip, b.angle_deg + 0]);
};

test('a crop turns and mirrors with what it shows', () => {
  assert.ok(!cropChanges(cropOf(null)));
  const c = cropOf({ ...cropOf(null), rect_norm: { x: 0.1, y: 0.2, w: 0.3, h: 0.4 }, angle_deg: 5 });
  nearRect(turnedOnce(c).rect_norm, { x: 0.4, y: 0.1, w: 0.4, h: 0.3 });
  same([1, 2, 3, 4].reduce((x) => turnedOnce(x), c), c);
  same(flipped(flipped(c)), c);
  const f = flipped(c);
  assert.equal(turnedOnce(f).quarter_turns, 3, 'a mirrored picture turns the other way first');
  assert.equal(f.angle_deg, -5);
  same([1, 2].reduce((x) => flipped(turnedOnce(x)), c), c);
});

test('a crop is dragged inside the picture and keeps the shape it was given', () => {
  nearRect(shapedRect(WHOLE, 1, size), { x: 0.21875, y: 0, w: 0.5625, h: 1 });
  nearRect(shapedRect(WHOLE, 4, size), { x: 0, y: 0.27777777777777773, w: 1, h: 0.4444444444444444 });
  const r = { x: 0.2, y: 0.2, w: 0.4, h: 0.4 };
  nearRect(dragCrop(r, 5, -5, null, null, size), { x: 0.6, y: 0, w: 0.4, h: 0.4 });
  nearRect(dragCrop(r, -0.1, 0.1, [-1, 1], null, size), { x: 0.1, y: 0.2, w: 0.5, h: 0.5 });
  nearRect(dragCrop(r, 0.1, 9, [1, 0], null, size), { x: 0.2, y: 0.2, w: 0.5, h: 0.4 });
  nearRect(dragCrop(r, 9, 0, [-1, 0], null, size), { x: 0.55, y: 0.2, w: 0.05, h: 0.4 });
  const square = shapedRect(r, 1, size);
  for (const [dx, dy, part] of [[0.1, 0, [1, 1]], [-9, -9, [-1, -1]], [9, 0, [1, -1]], [0, 0.2, [0, 1]]] as [number, number, [number, number]][]) {
    const d = dragCrop(square, dx, dy, part, 1, size);
    near(d.w * 1920, d.h * 1080, 1e-6, 'square');
    assert.ok(d.x >= -1e-9 && d.y >= -1e-9 && d.x + d.w <= 1 + 1e-9 && d.y + d.h <= 1 + 1e-9);
  }
});

test('a look is there while something is changed, and says what', () => {
  assert.equal(lookWith(null, { brightness: 0 }), null);
  const l = lookWith(null, { filter: 'mono' })!;
  assert.equal(lookName(l), 'Mono');
  assert.equal(lookName(lookWith(l, { contrast: 0.2 })), 'Mono, adjusted');
  assert.equal(lookName(lookWith(null, { contrast: 0.2 })), 'Adjusted');
  assert.equal(lookWith(l, { filter: null }), null);
  assert.equal(cutoutName(newCutout('person', { kind: 'blur', amount: 0.5 })), 'Blurred');
});

test('a key is made once for a moment, and every ready-made move can be played', () => {
  const at = { x: 0.5, y: 0.5 };
  const pose = { center_norm: at, scale: 1, rotation_deg: 0, opacity: 1 };
  const one = withKey([], S, pose);
  const two = withKey(one, 0, { ...pose, scale: 2 });
  assert.deepEqual(two.map((k) => k.at_ns), [0, S]);
  const again = withKey(two, S + 1000, { ...pose, opacity: 0.5 });
  assert.deepEqual(again.map((k) => [k.at_ns, k.opacity]), [[0, 1], [S, 0.5]]);
  assert.equal(keyNear(again, S / 2), null);
  for (const m of MOVES) {
    const keys = m.keys(3 * S, at);
    assert.ok(keys.every((k, i) => k.at_ns >= 0 && k.at_ns <= 3 * S && (i === 0 || k.at_ns > keys[i - 1].at_ns)), m.id);
  }
});

test('a place on the preview is a place on the picture, however it lies', () => {
  const lean = (15 * Math.PI) / 180;
  const maps: PictureMap[] = [
    mapOf({ x: 10, y: 20, w: 400, h: 200 }),
    [0, 400, -200, 0, 210, 20],
    [-400, 0, 0, 200, 410, 20],
    [400 * Math.cos(lean), 400 * Math.sin(lean), -200 * Math.sin(lean), 200 * Math.cos(lean), 60, -10],
  ];
  for (const m of maps) {
    const [a, b, c, d, e, f] = m;
    const p = onPicture(m, a * 0.3 + c * 0.7 + e, b * 0.3 + d * 0.7 + f);
    nearRect(p, { x: 0.3, y: 0.7 });
    nearRect(across(m, a + c, b + d), { x: 1, y: 1 });
    const box = pictureBox(m);
    near(box.w, 400, 1e-9);
    near(box.h, 200, 1e-9);
  }
  assert.deepEqual(maps.map((m) => Math.round(leanOf(m))), [0, 0, 0, 15]);
  nearRect(boundsOf(maps[1], WHOLE), { x: 10, y: 20, w: 200, h: 400 });
  assert.ok(!usable([0, 0, 0, 0, 1, 1]));
  assert.equal(pictureMap({ screen: null } as EditorFrame), null);
});

test('stickers are found by any of their words, and sounds have their own lane', () => {
  const groups = [
    { group: 'Stickers', items: [{ id: 'arrow', name: 'Arrow', words: 'point here' }] },
    { group: 'Smileys', items: [{ id: '😀', name: 'grinning face', words: 'smile happy' }] },
  ];
  assert.equal(findStickers(groups, ' '), groups);
  assert.deepEqual(findStickers(groups, 'Happy face').map((g) => g.items[0].id), ['😀']);
  assert.deepEqual(findStickers(groups, 'nothing'), []);
  const tracks: EditorTrack[] = [{ id: 'm', kind: 'music' }, { id: 'e', kind: 'music', effect: 'whoosh' }, { id: 'v', kind: 'voice_over' }];
  const on = (track_id: string) => soundKind(tracks, { id: 's', track_id, start_tl_ns: 0, src_in_ns: 0, src_out_ns: 1 });
  assert.deepEqual(['m', 'e', 'v'].map(on), ['music', 'effect', 'voice']);
});
