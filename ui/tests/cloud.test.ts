import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cloudApi, cloudItemText, cloudOutcomeText, type CloudItem } from '../src/lib/appinfo.ts';

const item = (o: Partial<CloudItem> = {}): CloudItem => ({
  name: 'c', title: 'Walk', device_name: 'Phone', mine: false, copied_at: 0, bytes: 200_000_000, here_bytes: 0, sent_bytes: 200_000_000, in_library: false, usable: true, ...o,
});

test('a copy says where it is from, how far its upload is, or what is wrong', () => {
  assert.equal(cloudItemText(item()), 'From Phone · 200 MB');
  assert.equal(cloudItemText(item({ device_name: '' })), 'From another device · 200 MB');
  assert.equal(cloudItemText(item({ mine: true })), 'From this Mac · 200 MB');
  assert.equal(cloudItemText(item({ mine: true, sent_bytes: 50_000_000 })), 'Uploading · 50 MB of 200 MB');
  assert.equal(cloudItemText(item({ problem: 'iCloud is full.' })), 'iCloud is full.');
});

test('outcomes are said once and a cancelled copy says nothing', () => {
  assert.equal(cloudOutcomeText({ op: 'take', title: 'Walk', ok: false, cancelled: true }), null);
  assert.equal(cloudOutcomeText({ op: 'take', title: 'Walk', ok: true }), '“Walk” is in the Library.');
  assert.equal(cloudOutcomeText({ op: 'take', title: 'Walk', ok: true, already: true }), '“Walk” was already in the Library.');
  assert.equal(cloudOutcomeText({ op: 'put', title: 'Walk', ok: true }), '“Walk” is in iCloud. It uploads in the background.');
  assert.equal(cloudOutcomeText({ op: 'put', title: 'Walk', ok: false, error: 'It is full.' }), '“Walk” wasn’t copied. It is full.');
});

test('the mock copies one recording at a time and an added copy leaves iCloud', async () => {
  const before = await cloudApi.status();
  assert.ok(before.available && before.on && before.ready);
  const theirs = before.items!.find((i) => !i.mine)!;
  await cloudApi.take(theirs.name);
  await assert.rejects(cloudApi.take(theirs.name), /still being copied/);
  await new Promise((r) => setTimeout(r, 400));
  const after = await cloudApi.status();
  assert.equal(after.last?.ok, true);
  assert.ok(!after.items!.some((i) => i.name === theirs.name));
  await cloudApi.enable(false);
  assert.deepEqual(await cloudApi.status(), { available: true, on: false });
  await cloudApi.enable(true);
});
