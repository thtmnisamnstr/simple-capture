import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NS, dragSound, findStickers, soundLen, type Sound } from '../src/lib/editor.ts';
import { poseAt, type MotionKey } from '../src/lib/motion.ts';
import { dragPicture, pictureAt, pictureLabel, pictureSize, pictureSpot, respeedFilm, shifted, type Picture } from '../src/lib/pictures.ts';
import { dragText, newTextItem, textAt, textSpot } from '../src/lib/text.ts';

const key = (at_ns: number, x: number, scale = 1): MotionKey => ({ at_ns, center_norm: { x, y: 0.5 }, scale, rotation_deg: 0, opacity: 1, easing: 'linear' });
const picture = (more: Partial<Picture> = {}): Picture => ({
  id: 'p', file: 'assets/a.png', px: { w: 800, h: 400 }, start_tl_ns: 10 * NS, end_tl_ns: 14 * NS, layer: 0,
  center_norm: { x: 0.5, y: 0.5 }, size_norm: 0.5, rotation_deg: 0, opacity: 1, corner_radius: 0, fade_ns: 0, ...more,
});
const film = { track_id: 'film-1', src_in_ns: 2 * NS, speed: { num: 2, den: 1 } };

test('a picture that stays still is changed itself, one that moves gets a key', () => {
  const still = pictureAt(picture(), 11 * NS, { size: 0.8 });
  assert.equal(still.size_norm, 0.8);
  assert.deepEqual(still.motion, []);

  const moving = picture({ motion: [key(0, 0.2), key(4 * NS, 0.8)] });
  assert.ok(Math.abs(pictureSpot(moving, 12 * NS).center_norm.x - 0.5) < 1e-9);
  const put = pictureAt(moving, 12 * NS, { center_norm: { x: 0.1, y: 0.9 }, size: 1 });
  assert.equal(put.size_norm, 0.5, 'its own size stays');
  assert.deepEqual(put.motion!.map((k) => [k.at_ns / NS, k.center_norm.x, k.scale]), [[0, 0.2, 1], [2, 0.1, 2], [4, 0.8, 1]]);
  assert.equal(pictureSpot(put, 12 * NS).size, 1);
});

test('a change while the playhead is outside an item is made at its nearer end', () => {
  const moving = picture({ motion: [key(NS, 0.2), key(2 * NS, 0.8)] });
  const at = (tl: number) => pictureAt(moving, tl, { rotation_deg: 9 }).motion!.map((k) => [k.at_ns / NS, k.rotation_deg]);
  assert.deepEqual(at(20 * NS), [[1, 0], [2, 0], [4, 9]]);
  assert.deepEqual(at(3 * NS), [[0, 9], [1, 0], [2, 0]]);
  const t = { ...newTextItem('t', NS), motion: [key(0, 0.2)] };
  assert.deepEqual(textAt(t, 99 * NS, { size: 2 }).motion!.map((k) => k.at_ns), [0, t.end_tl_ns - t.start_tl_ns]);
});

test('a trimmed start leaves the rest as it was', () => {
  const p = picture({ film, motion: [key(0, 0.2), key(4 * NS, 0.8)] });
  const t = dragPicture(p, 11 * NS, 14 * NS);
  assert.equal(t.film!.src_in_ns, 4 * NS, 'one second on the timeline is two of the file');
  assert.deepEqual(t.motion!.map((k) => k.at_ns / NS), [0, 3]);
  for (const at of [11, 12, 13.5]) assert.ok(Math.abs(pictureSpot(t, at * NS).center_norm.x - pictureSpot(p, at * NS).center_norm.x) < 1e-9, `at ${at}`);
  const longer = dragPicture(p, 5 * NS, 14 * NS);
  assert.deepEqual([longer.start_tl_ns / NS, longer.film!.src_in_ns], [9, 0], 'no further than its file starts');
  const moved = dragPicture(p, 12 * NS, 16 * NS);
  assert.deepEqual([moved.film!.src_in_ns, moved.motion!.length], [2 * NS, 2]);
  assert.equal(dragPicture(p, 10 * NS, 12 * NS).film!.src_in_ns, 2 * NS);
});

test('a video at another speed shows the same part of its file', () => {
  const slow = respeedFilm(picture({ film, motion: [key(4 * NS, 0.8)] }), { num: 1, den: 1 });
  assert.equal(slow.end_tl_ns, 18 * NS);
  assert.equal(slow.motion![0].at_ns, 8 * NS);
});

test('a copy lies beside the first, moves and all', () => {
  const c = shifted(picture({ motion: [key(0, 0.2), key(NS, 0.4)] }), 0.05, 0.05);
  assert.deepEqual([c.center_norm.x, ...c.motion!.map((k) => k.center_norm.x)].map((x) => +x.toFixed(6)), [0.55, 0.25, 0.45]);
});

test('a cropped picture keeps the size of its longer side', () => {
  const crop = { rect_norm: { x: 0, y: 0, w: 0.25, h: 1 }, quarter_turns: 0, flip: false, angle_deg: 0 };
  assert.deepEqual(pictureSize(picture({ crop }), { w: 1920, h: 1080 }), { w: 270, h: 540 });
});

test('what a picture is called', () => {
  assert.deepEqual([picture(), picture({ film }), picture({ sticker: '🔥' }), picture({ sticker: 'arrow-curved' })].map(pictureLabel), ['Picture', 'Video', '🔥', 'Sticker']);
});

test('text moves by keys too', () => {
  const t = { ...newTextItem('t', NS), motion: [key(0, 0.2), key(2 * NS, 0.6)] };
  const put = textAt(t, 2 * NS, { rotation_deg: 30 });
  assert.equal(put.transform.rotation_deg, 0);
  assert.equal(textSpot(put, 2 * NS).rotation_deg, 30);
  const cut = dragText(t, 2 * NS, t.end_tl_ns);
  assert.ok(Math.abs(poseAt(cut.motion, 0)!.center_norm.x - 0.4) < 1e-9);
  assert.deepEqual(dragText(t, 2 * NS, t.end_tl_ns + NS).motion, t.motion);
});

test('a sound at another speed is as long as it plays', () => {
  const s: Sound = { id: 's', track_id: 'm', start_tl_ns: 4 * NS, src_in_ns: 2 * NS, src_out_ns: 8 * NS, speed: { num: 2, den: 1 } };
  assert.equal(soundLen(s), 3 * NS);
  assert.deepEqual(dragSound(s, 20 * NS, 5 * NS, 7 * NS), { ...s, start_tl_ns: 5 * NS, src_in_ns: 4 * NS });
  assert.equal(dragSound(s, 20 * NS, 4 * NS, 8 * NS).src_out_ns, 10 * NS);
  assert.equal(dragSound(s, 9 * NS, 4 * NS, 8 * NS).src_out_ns, 9 * NS);
});

test('stickers are found by any of their words', () => {
  const groups = [{ group: 'A', items: [{ id: '🔥', name: 'Fire', words: 'hot flame' }] }, { group: 'B', items: [{ id: '👍', name: 'Thumbs Up', words: 'yes' }] }];
  assert.deepEqual(findStickers(groups, ' HOT fi ').map((g) => g.group), ['A']);
  assert.equal(findStickers(groups, 'nothing').length, 0);
  assert.equal(findStickers(groups, '').length, 2);
});
