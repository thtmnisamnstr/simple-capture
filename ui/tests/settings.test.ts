import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mergeCalls } from '../src/lib/api.ts';
import { keepEdits } from '../src/lib/settings.ts';

test('a change made here survives settings saved by another window', () => {
  const known = { fps: 30, mic: 'a', key: { x: 0.1, y: 0.2 } };
  const moved = { ...known, key: { x: 0.5, y: 0.5 } };
  assert.deepEqual(keepEdits(known, { ...known, mic: 'b' }, moved), { ...moved, mic: 'b' });
  assert.deepEqual(keepEdits(known, { ...known, key: { x: 0.1, y: 0.2 } }, moved), moved, 'equal values are no edit');
  assert.deepEqual(keepEdits(known, { ...known, fps: 60 }, { ...known, fps: 24 }), { ...known, fps: 60 }, 'the edit here is saved next');
});

test("the echo of this window's own save does not undo what changed after it", () => {
  const saved = { fps: 60, mic: 'a' };
  assert.deepEqual(keepEdits(saved, { fps: 60, mic: 'b' }, saved), { fps: 60, mic: 'b' });
  assert.deepEqual(keepEdits(saved, { fps: 30, mic: 'a' }, saved), { fps: 30, mic: 'a' }, 'nor a change back');
});

test('calls during a run share one run after it', async () => {
  let runs = 0;
  let finish = () => {};
  const load = mergeCalls(() => {
    runs++;
    return new Promise<void>((r) => (finish = r));
  });
  const first = load();
  const later = [load(), load(), load()];
  assert.equal(runs, 1);
  finish();
  await first;
  await new Promise((r) => setTimeout(r));
  assert.equal(runs, 2);
  finish();
  await Promise.all(later);
  void load();
  assert.equal(runs, 3, 'a call after them runs at once');
});

test('a failed run does not hold up the next', async () => {
  let runs = 0;
  const load = mergeCalls(async () => {
    if (++runs === 1) throw new Error('no');
  });
  const first = load();
  const second = load();
  await assert.rejects(first);
  await second;
  assert.equal(runs, 2);
});
