import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keysFromEvent, keysLabel, shownKeys } from '../src/lib/shortcuts.ts';

const ev = (code: string, mods: Partial<Record<'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey', boolean>> = {}) => ({
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...mods,
});

test('shortcut keys from a keydown, in a fixed modifier order', () => {
  assert.equal(keysFromEvent(ev('KeyR', { shiftKey: true, altKey: true })), 'Alt+Shift+KeyR');
  assert.equal(keysFromEvent(ev('Digit5', { metaKey: true, ctrlKey: true })), 'Control+Super+Digit5');
  assert.equal(keysFromEvent(ev('F5')), 'F5');
  assert.equal(keysFromEvent(ev('ShiftLeft', { shiftKey: true })), null);
  assert.equal(keysFromEvent(ev('MetaRight', { metaKey: true })), null);
});

test('shortcut labels read like the OS writes them', () => {
  assert.equal(keysLabel('Alt+Shift+KeyR', true), '⌥⇧R');
  assert.equal(keysLabel('Super+Control+Digit1', true), '⌃⌘1');
  assert.equal(keysLabel('Alt+Shift+KeyR', false), 'Alt+Shift+R');
  assert.equal(keysLabel('Control+Super+ArrowUp', false), 'Ctrl+Win+↑');
  assert.equal(keysLabel('', true), 'None');
});

test('keys shown in a video use the characters of the keyboard in use', () => {
  const press = (code: string, key: string, mods = {}) => ({ ...ev(code, mods), key });
  assert.equal(shownKeys(press('KeyP', 'P', { metaKey: true, shiftKey: true }), true), '⇧⌘P');
  assert.equal(shownKeys(press('KeyP', 'P', { ctrlKey: true, shiftKey: true }), false), 'Ctrl + Shift + P');
  assert.equal(shownKeys(press('KeyQ', 'a', { metaKey: true }), true), '⌘A');
  assert.equal(shownKeys(press('KeyR', '®', { altKey: true }), true), '⌥R');
  assert.equal(shownKeys(press('Digit4', '$', { metaKey: true, shiftKey: true }), true), '⇧⌘4');
  assert.equal(shownKeys(press('Equal', '=', { ctrlKey: true }), false), 'Ctrl + =');
  assert.equal(shownKeys(press('Equal', '+', { ctrlKey: true, shiftKey: true }), false), 'Ctrl + Shift + +');
  assert.equal(shownKeys(press('Escape', 'Escape'), true), '⎋');
  assert.equal(shownKeys(press('Enter', 'Enter', { metaKey: true }), true), '⌘↩');
  assert.equal(shownKeys(press('ShiftLeft', 'Shift', { shiftKey: true }), true), null);
});
