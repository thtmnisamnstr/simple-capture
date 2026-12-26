import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DESTINATIONS, destinationOf, forFormat, sizeOptions } from '../src/lib/exporting.ts';

test('every destination round-trips through destinationOf', () => {
  for (const d of DESTINATIONS) assert.equal(destinationOf(d.settings()), d.id, d.id);
});

test('hand-made settings match no destination', () => {
  assert.equal(destinationOf({ ...forFormat('mp4'), quality: { tier: 'custom', crf: 30, kbps: null } }), null);
});

test('email stays under the attachment limit and vertical asks for 9:16', () => {
  const email = DESTINATIONS.find((d) => d.id === 'email')!.settings();
  assert.deepEqual(email.quality, { tier: 'target_size', mb: 18 });
  const vertical = DESTINATIONS.find((d) => d.id === 'vertical')!;
  assert.equal(vertical.frame, '9:16');
  assert.equal(vertical.settings().fps, 60);
});

test('the Size menu lists the long side the vertical destination sets', () => {
  const vertical = DESTINATIONS.find((d) => d.id === 'vertical')!.settings();
  const video = sizeOptions(false, { w: 2880, h: 1800 }, vertical.size);
  assert.deepEqual(video.find(([k]) => k === 'long:1920'), ['long:1920', 'Long side 1920']);
  assert.equal(video.at(-1)![0], 'custom');
  const gif = sizeOptions(true, null, { kind: 'long', value: 960 });
  assert.deepEqual(gif.filter(([k]) => k.startsWith('long:')), [['long:960', 'Long side 960 (default)']]);
  assert.equal(sizeOptions(false, null, { kind: 'class', value: 1080 }).some(([k]) => k.startsWith('long:')), false);
});
