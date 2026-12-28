import { test } from 'node:test';
import assert from 'node:assert/strict';
import { LINE_HEIGHT, rollTo, type Notes } from '../src/lib/notes.ts';

const notes: Notes = { text: '', font_px: 20, lines_per_min: 30, follow_recording: true };

test('notes scroll one line at the set speed, whatever their size', () => {
  let at = 0;
  for (let i = 0; i < 200; i++) at = rollTo(at, Math.floor(at), 10, notes);
  assert.ok(Math.abs(at - 20 * LINE_HEIGHT) < 0.01, `${at}`);
  let big = 0;
  for (let i = 0; i < 200; i++) big = rollTo(big, big, 10, { ...notes, font_px: 40 });
  assert.ok(Math.abs(big - 2 * at) < 0.01);
});

test('scrolling by hand is kept, and a stall does not jump ahead', () => {
  assert.ok(rollTo(100, 400, 16, notes) > 400);
  assert.ok(rollTo(100, 100, 60_000, notes) < 105);
});
