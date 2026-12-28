import { test } from 'node:test';
import assert from 'node:assert/strict';

import { forFormat, forPlace, sizeOptions, type Place } from '../src/lib/exporting.ts';
import list from '../src/lib/places.json' with { type: 'json' };

const places = list as unknown as Place[];
const place = (id: string) => places.find((p) => p.id === id)!;

test('TikTok, Reels, Shorts and YouTube each have a shortcut of their own, first', () => {
  assert.deepEqual(places.slice(0, 4).map((p) => p.name), ['TikTok', 'Instagram Reels', 'YouTube Shorts', 'YouTube']);
});

test('a place brings its own settings and keeps the folder, name and cover file', () => {
  const now = { ...forFormat('gif'), out_dir: '/Volumes/Videos', name: '{title} {size}', separate: true, cover_file: true };
  const st = forPlace(place('tiktok'), now);
  assert.deepEqual([st.format, st.frame, st.made_for, st.separate], ['mp4', '9:16', 'tiktok', false]);
  assert.deepEqual([st.out_dir, st.name, st.cover_file], ['/Volumes/Videos', '{title} {size}', true]);
  st.gif.quality = 1;
  assert.notEqual(place('tiktok').settings.gif.quality, 1, 'the table is not changed');
});

test('a place that is Svelte state, a proxy, is copied too', () => {
  const live = new Proxy(place('reels'), { get: (o, k) => (k === 'settings' ? new Proxy(o.settings, {}) : Reflect.get(o, k)) });
  assert.equal(forPlace(live, forFormat('mp4')).max_kbps, 18_000);
});

test('going from TikTok to YouTube goes back to the project’s own frame', () => {
  const st = forPlace(place('youtube'), forPlace(place('tiktok'), forFormat('mp4')));
  assert.deepEqual([st.frame ?? null, st.made_for, st.upscale], [null, 'youtube', false]);
});

test('email stays under the attachment limit', () => {
  assert.deepEqual(place('email').settings.quality, { tier: 'target_size', mb: 18 });
});

test('the Size menu lists the long side the vertical destination sets', () => {
  const vertical = place('tiktok').settings;
  const video = sizeOptions(false, { w: 2880, h: 1800 }, vertical.size);
  assert.deepEqual(video.find(([k]) => k === 'long:1920'), ['long:1920', 'Long side 1920']);
  assert.equal(video.at(-1)![0], 'custom');
  const gif = sizeOptions(true, null, { kind: 'long', value: 960 });
  assert.deepEqual(gif.filter(([k]) => k.startsWith('long:')), [['long:960', 'Long side 960 (default)']]);
  assert.equal(sizeOptions(false, null, { kind: 'class', value: 1080 }).some(([k]) => k.startsWith('long:')), false);
});
