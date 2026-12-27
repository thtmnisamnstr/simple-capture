import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLUR_DEFAULT_RECT, isStacked, isHold, onTimeline, recSpan, spanClip, NS, drawnShape, frameWith, newZoom, reshape, panZoom, isNews, itemRows, zoomLabel, zoomView, blurLabel, drawnRect, firstSpan, newRedaction, formatTime, keyAt, locate, markerJump, recToTl, snapTo, starts, tickStep, tlLen, wholeNs, stackRows, stepKey, perFrame, undoSteps, type Clip, type ProjectCanvas } from '../src/lib/editor.ts';
import type { CameraKey } from '../src/lib/types.ts';

const clip = (a: number, b: number, num = 1, den = 1): Clip => ({
  id: `${a}-${b}`,
  src_in_rec_ns: a * NS,
  src_out_rec_ns: b * NS,
  speed: { num, den },
  muted: false,
});

const upTo = (s: number) => ({ src_in_rec_ns: 0, src_out_rec_ns: s * NS });

test('timeline maths match the Rust edit model', () => {
  const clips = [clip(0, 4), clip(10, 14, 2, 1), clip(20, 21, 1, 2)];
  assert.deepEqual(clips.map(tlLen), [4 * NS, 2 * NS, 2 * NS]);
  const st = starts(clips);
  assert.deepEqual(st, [0, 4 * NS, 6 * NS, 8 * NS]);
  assert.equal(locate(clips, st, 3 * NS)?.rec_ns, 3 * NS);
  assert.deepEqual(locate(clips, st, 5 * NS), { index: 1, start: 4 * NS, end: 6 * NS, rec_ns: 12 * NS });
  assert.equal(locate(clips, st, 7 * NS)?.rec_ns, 20.5 * NS);
  assert.equal(locate(clips, st, 8 * NS), null);
  assert.deepEqual(recToTl(clips, st, 12 * NS), [5 * NS]);
  assert.deepEqual(recToTl([clip(0, 5), clip(0, 5)], starts([clip(0, 5), clip(0, 5)]), 2 * NS), [2 * NS, 7 * NS]);
});

test('formatting, snapping and ticks', () => {
  assert.equal(formatTime(0), '0:00.0');
  assert.equal(formatTime(61.25 * NS), '1:01.2');
  assert.equal(formatTime(3725 * NS), '1:02:05.0');
  assert.equal(formatTime(1.5 * NS, 30), '0:01:15');
  assert.equal(snapTo(1.01 * NS, [NS, 2 * NS], 0.05 * NS), NS);
  assert.equal(snapTo(1.2 * NS, [NS, 2 * NS], 0.05 * NS), 1.2 * NS);
  assert.equal(tickStep(40), 2 * NS);
  assert.equal(tickStep(400), 0.25 * NS);
});

test('the key in effect is the last at or before the time', () => {
  const k = (t: number) => ({ t_rec_ns: t }) as CameraKey;
  assert.equal(keyAt([], 5), null);
  assert.equal(keyAt([k(0), k(10)], 5)?.t_rec_ns, 0);
  assert.equal(keyAt([k(0), k(10)], 10)?.t_rec_ns, 10);
  assert.equal(keyAt([k(3)], 1)?.t_rec_ns, 3);
});

test('edit ops send whole nanoseconds, however deep', () => {
  const op = { kind: 'set_text', item: { start_tl_ns: 1.2 * 1e9 + 0.4, style: { size: 12.5 }, keys: [{ t_tl_ns: 3.7 }] } };
  const w = wholeNs(op);
  assert.equal(w.item.start_tl_ns, 1_200_000_000);
  assert.equal(w.item.keys[0].t_tl_ns, 4);
  assert.equal(w.item.style.size, 12.5, 'only times are rounded');
});

test('overlapping items stack; the rest share the first row', () => {
  const it = (id: string, s: number, e: number) => ({ id, start_tl_ns: s, end_tl_ns: e });
  const { rows, row } = stackRows([it('a', 0, 10), it('b', 5, 15), it('c', 10, 20), it('d', 6, 8), it('e', 30, 40)]);
  assert.equal(rows, 3);
  assert.deepEqual(['a', 'b', 'c', 'd', 'e'].map((k) => row.get(k)), [0, 1, 0, 2, 0]);
  assert.equal(stackRows([]).rows, 1);
});

test('undo-step keys differ per item and per control', () => {
  assert.equal(stepKey('size', 'a'), stepKey('size', 'a'));
  assert.notEqual(stepKey('size', 'a'), stepKey('size', 'b'));
  assert.notEqual(stepKey('size', 'a'), stepKey('lh', 'a'));
});

test('a seal waits for the edit sent before it, even when that edit is slow', async () => {
  const log: string[] = [];
  const steps = undoSteps(async () => void log.push('seal'));
  let finish!: () => void;
  const slow = steps.track(new Promise<void>((r) => (finish = r)).then(() => void log.push('edit')));
  const sealed = steps.seal();
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(log, []);
  finish();
  await Promise.all([slow, sealed]);
  assert.deepEqual(log, ['edit', 'seal']);
});

test('a drag sends its latest value once a frame and nothing after flush', () => {
  const sent: number[] = [];
  const frames: (() => void)[] = [];
  const drag = perFrame<number>((v) => void sent.push(v), (f) => frames.push(f));
  drag.push(1);
  drag.push(2);
  assert.equal(frames.length, 1);
  frames.shift()!();
  assert.deepEqual(sent, [2]);
  drag.push(3);
  drag.flush();
  assert.deepEqual(sent, [2, 3]);
  frames.shift()!();
  drag.flush();
  assert.deepEqual(sent, [2, 3]);
});

test('a failed edit or seal does not stop later seals', async () => {
  let seals = 0;
  const steps = undoSteps(async () => {
    seals += 1;
    if (seals === 1) throw new Error('no project open');
  });
  await assert.rejects(steps.track(Promise.reject(new Error('bad edit'))));
  await steps.seal();
  await steps.seal();
  assert.equal(seals, 2);
});

test('; and \' jump to the marker before and after the playhead', () => {
  const markers = [
    { id: 'm1', tl_ns: 2 * NS },
    { id: 'm2', tl_ns: 5 * NS, label: 'Intro done' },
    { id: 'm1', tl_ns: 9 * NS },
  ];
  const eps = NS / 60;
  assert.equal(markerJump(markers, 0, 1, eps), 2 * NS);
  assert.equal(markerJump(markers, 2 * NS, 1, eps), 5 * NS, 'the marker under the playhead is skipped');
  assert.equal(markerJump(markers, 5 * NS + eps / 2, 1, eps), 9 * NS);
  assert.equal(markerJump(markers, 9 * NS, 1, eps), null);
  assert.equal(markerJump(markers, 9 * NS, -1, eps), 5 * NS);
  assert.equal(markerJump(markers, 3 * NS, -1, eps), 2 * NS);
  assert.equal(markerJump(markers, 2 * NS, -1, eps), null);
  assert.equal(markerJump([], 3 * NS, 1, eps), null);
});

test('blur boxes: added, drawn and listed as on the phone', () => {
  const b = newRedaction('a', 2 * NS, upTo(10));
  assert.deepEqual(b.rect_norm, BLUR_DEFAULT_RECT);
  assert.deepEqual([b.start_rec_ns, b.end_rec_ns, b.style], [2 * NS, 5 * NS, 'pixelate']);
  const drawnBox = newRedaction('d', 9.95 * NS, upTo(10), { x: 0.1, y: 0.2, w: 0.3, h: 0.4 });
  assert.deepEqual(drawnBox.rect_norm, { x: 0.1, y: 0.2, w: 0.3, h: 0.4 });
  assert.deepEqual([drawnBox.start_rec_ns, drawnBox.end_rec_ns], [9.9 * NS, 10 * NS]);
  b.rect_norm.x = 0.9;
  assert.equal(BLUR_DEFAULT_RECT.x, 0.35, 'a new box never shares the default rect');

  const near = (r: { x: number; y: number; w: number; h: number } | null) => r && Object.values(r).map((v) => Math.round(v * 1000) / 1000);
  assert.deepEqual(near(drawnRect({ x: 0.6, y: 0.7 }, { x: 0.2, y: 0.1 })), [0.2, 0.1, 0.4, 0.6], 'any direction');
  assert.deepEqual(near(drawnRect({ x: -0.3, y: 0.5 }, { x: 0.5, y: 1.4 })), [0, 0.5, 0.5, 0.5], 'clamped to the picture');
  assert.equal(drawnRect({ x: 0.5, y: 0.5 }, { x: 0.51, y: 0.9 }), null, 'too narrow');
  assert.equal(drawnRect({ x: 0.5, y: 0.5 }, { x: 0.5, y: 0.5 }), null, 'a click is not a box');
  assert.ok(drawnRect({ x: 0.5, y: 0.5 }, { x: 0.52, y: 0.52 }));

  assert.equal(blurLabel('pixelate'), 'Blur box');
  assert.equal(blurLabel('black'), 'Black box');

  const clips = [clip(0, 4), clip(10, 14, 2, 1)];
  const late = { ...newRedaction('late', 11 * NS, upTo(14)), style: 'black' as const };
  const gone = newRedaction('gone', 6 * NS, upTo(8));
  assert.deepEqual(firstSpan(clips, late), [4.5 * NS, 6 * NS]);
  assert.equal(firstSpan(clips, gone), null);
  const rows = itemRows(clips, [late, gone, newRedaction('first', NS, upTo(4))], (b) => blurLabel(b.style));
  assert.deepEqual(
    rows.map((r) => [r.id, r.label, r.at]),
    [
      ['first', 'Blur box', NS],
      ['gone', 'Blur box', null],
      ['late', 'Black box', 4.5 * NS],
    ],
  );
});

test('zooms: added between their neighbours, kept inside the picture and panned by dragging', () => {
  const c = clip(0, 20);
  const a = newZoom('a', 2 * NS, c, [])!;
  assert.deepEqual([a.start_rec_ns, a.end_rec_ns, a.scale], [2 * NS, 5 * NS, 1.8]);
  assert.equal(newZoom('b', 3 * NS, c, [a]), null, 'one is here already');
  const before = newZoom('b', 1 * NS, c, [a])!;
  assert.deepEqual([before.start_rec_ns, before.end_rec_ns], [NS, 2 * NS], 'up to the next one');
  const last = newZoom('c', 19.95 * NS, c, [a])!;
  assert.deepEqual([last.start_rec_ns, last.end_rec_ns], [19.7 * NS, 20 * NS]);
  const tight = { ...a, id: 't', start_rec_ns: 5.2 * NS, end_rec_ns: 6 * NS };
  assert.equal(newZoom('d', 5.1 * NS, c, [a, tight]), null, 'no room between two');

  assert.deepEqual(zoomView({ scale: 2, focus_norm: { x: 0.5, y: 0 } }), { x: 0.25, y: 0, w: 0.5, h: 0.5 });
  const z = { ...a, scale: 2, focus_norm: { x: 0, y: 0.5 } };
  assert.deepEqual(panZoom(z, -0.1, 0).focus_norm, { x: 0.35, y: 0.5 }, 'moves at once from an edge');
  assert.deepEqual(panZoom(z, 0.9, -0.9).focus_norm, { x: 0.25, y: 0.75 });

  assert.deepEqual(
    itemRows([clip(0, 4), clip(10, 14)], [a, { ...a, id: 'gone', start_rec_ns: 6 * NS, end_rec_ns: 8 * NS }], zoomLabel).map((r) => [r.id, r.label, r.at]),
    [
      ['a', 'Zoom 1.8×', 2 * NS],
      ['gone', 'Zoom 1.8×', null],
    ],
  );
});

test('a frame with nothing to show is no frame', () => {
  assert.deepEqual(frameWith(null, { padding_1080: 60 }), { padding_1080: 60, radius_1080: 0, shadow: 0 });
  assert.equal(frameWith({ padding_1080: 60, radius_1080: 0, shadow: 0 }, { padding_1080: 0 }), null);
});

test('drawings: a click draws nothing, and moving or reshaping stays on the picture', () => {
  assert.equal(drawnShape('arrow', { x: 0.5, y: 0.5 }, { x: 0.505, y: 0.5 }), null);
  assert.equal(drawnShape('box', { x: 0.1, y: 0.5 }, { x: 0.9, y: 0.5 }), null, 'a flat box');
  const flat = drawnShape('arrow', { x: 0.1, y: 0.5 }, { x: 1.9, y: 0.5 });
  assert.deepEqual(flat, { from_norm: { x: 0.1, y: 0.5 }, to_norm: { x: 1, y: 0.5 } });

  const a = { id: 'a', start_rec_ns: 0, end_rec_ns: NS, kind: 'box', from_norm: { x: 0.25, y: 0.25 }, to_norm: { x: 0.5, y: 0.75 }, color: [1, 0, 0, 1] as [number, number, number, number], width_1080: 8 };
  const moved = reshape(a, 0.75, -0.5, 'all');
  assert.deepEqual([moved.from_norm, moved.to_norm], [{ x: 0.75, y: 0 }, { x: 1, y: 0.5 }], 'keeps its size at the edges');
  const corner = reshape(a, 0.125, 0.125, 'from_to');
  assert.deepEqual([corner.from_norm, corner.to_norm], [{ x: 0.375, y: 0.25 }, { x: 0.5, y: 0.875 }]);
  assert.equal(reshape(a, 0.25, 0, 'from'), a, 'never flattened to nothing');
});

const heldAt = (rec: number, lenNs: number): Clip =>
  ({ id: 'h', src_in_rec_ns: rec, src_out_rec_ns: rec + 10_000, speed: { num: 1, den: lenNs / 10_000 }, muted: true, hidden: false }) as Clip;
const plainClip = (a: number, b: number): Clip =>
  ({ id: `${a}`, src_in_rec_ns: a, src_out_rec_ns: b, speed: { num: 1, den: 1 }, muted: false, hidden: false }) as Clip;

test('a held frame is told apart from a slowed-down clip', () => {
  const S = 1e9;
  assert.equal(isHold(heldAt(4 * S, 2 * S)), true);
  assert.equal(tlLen(heldAt(4 * S, 2 * S)), 2 * S);
  assert.equal(isHold({ ...plainClip(0, S), speed: { num: 1, den: 2 } }), false);
});

test('a box over a held frame is one bar, and moving its end keeps the recording span', () => {
  const S = 1e9;
  const clips = [plainClip(0, 4 * S), heldAt(4 * S, 2 * S), plainClip(4 * S, 10 * S)];
  const box = { start_rec_ns: 3 * S, end_rec_ns: 8 * S };
  assert.deepEqual(onTimeline(clips, box), [[3 * S, 10 * S]]);
  assert.deepEqual(recSpan(clips, 3 * S, 10 * S), [3 * S, 8 * S]);
  assert.deepEqual(recSpan(clips, 4 * S, 9 * S), [4 * S, 7 * S]);
  assert.deepEqual(recSpan(clips, 4 * S, 5 * S), [4 * S, 4 * S + 1e8]);
  assert.deepEqual(onTimeline(clips, { start_rec_ns: S, end_rec_ns: 4 * S }), [[S, 4 * S]]);
  assert.deepEqual(recToTl(clips, starts(clips), 4 * S), [4 * S]);
});

test('something new on a held frame covers the recording around it', () => {
  const S = 1e9;
  const clips = [plainClip(0, 4 * S), heldAt(4 * S, 2 * S), plainClip(4 * S, 10 * S)];
  assert.equal(spanClip(clips, 1, 4 * S), clips[2]);
  assert.equal(spanClip(clips, 0, S), clips[0]);
  assert.equal(spanClip([heldAt(4 * S, S)], 0, 4 * S).src_out_rec_ns, 7 * S);
});

test('the screen goes above the camera only in a frame taller than wide', () => {
  const c = (aspect: ProjectCanvas['aspect'], ratio = { num: 16, den: 9 }) =>
    ({ aspect, ratio, fit: 'contain', background: { kind: 'solid', color: [0, 0, 0, 1] }, screen_above: 0.5 }) as ProjectCanvas;
  assert.deepEqual((['original', '16:9', '4:3', '1:1', '4:5', '9:16'] as const).map((a) => isStacked(c(a))), [false, false, false, false, true, true]);
  assert.ok(isStacked(c('original', { num: 9, den: 19 })));
  assert.ok(!isStacked({ ...c('9:16'), screen_above: null }));
});

test('the second copy of an edit is no news, so it cannot move the playhead back', () => {
  assert.ok(isNews({ revision: 4 }, 3));
  assert.ok(!isNews({ revision: 3, playhead_tl_ns: 0 }, 3));
  assert.ok(!isNews({ revision: 2 }, 3));
  assert.ok(isNews({}, 3));
  assert.ok(isNews({ revision: 0 }, -1), 'everything is news after another project opens');
});
