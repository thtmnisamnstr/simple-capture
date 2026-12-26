import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { EDITOR_COMMANDS, keyCommand, menuCommand } from '../src/lib/editorkeys.ts';

type Row = [string, string, string] | '-';
const menus: Record<string, Row[]> = JSON.parse(readFileSync(new URL('./editor_menu.json', import.meta.url), 'utf8'));
const items = Object.values(menus)
  .flat()
  .filter((r): r is [string, string, string] => r !== '-');

const KEYS: Record<string, string> = {
  space: ' ',
  left: 'ArrowLeft',
  right: 'ArrowRight',
  up: 'ArrowUp',
  down: 'ArrowDown',
  semicolon: ';',
  quote: "'",
  equal: '=',
  minus: '-',
  home: 'Home',
  end: 'End',
  backspace: 'Backspace',
  escape: 'Escape',
};

function press(accel: string) {
  const parts = accel.split('+');
  const name = parts.pop()!;
  return {
    key: KEYS[name.toLowerCase()] ?? name.toLowerCase(),
    shiftKey: parts.includes('Shift'),
    metaKey: parts.includes('CmdOrCtrl'),
    ctrlKey: false,
  };
}

function runner() {
  const ran: string[] = [];
  const actions = Object.fromEntries(EDITOR_COMMANDS.map((c) => [c, () => ran.push(c)])) as Record<string, () => void>;
  return { ran, run: (c: string | null) => c && actions[c]() };
}

test('every Playback and Timeline item runs the same action as its key', () => {
  assert.equal(items.length, EDITOR_COMMANDS.length);
  for (const [id, title, accel] of items) {
    const byMenu = runner();
    byMenu.run(menuCommand({ command: id }));
    assert.deepEqual(byMenu.ran, [id], title);
    if (!accel) continue;
    const byKey = runner();
    byKey.run(keyCommand(press(accel)));
    assert.deepEqual(byKey.ran, byMenu.ran, `${title} (${accel})`);
  }
});

test('the menus list the commands in the phone order', () => {
  assert.deepEqual(
    items.map((r) => r[0]),
    [...EDITOR_COMMANDS],
  );
  assert.deepEqual(Object.keys(menus), ['Playback', 'Timeline']);
});

test('the editor keys it already had still work', () => {
  const k = (key: string, mods: Partial<{ shiftKey: boolean; metaKey: boolean; ctrlKey: boolean }> = {}) =>
    keyCommand({ key, shiftKey: false, metaKey: false, ctrlKey: false, ...mods });
  assert.equal(k('S', { shiftKey: true }), 'split');
  assert.equal(k('Delete'), 'delete');
  assert.equal(k('+', { metaKey: true }), 'zoom_in');
  assert.equal(k('e', { ctrlKey: true }), 'export');
  assert.equal(k('n', { metaKey: true }), null);
  assert.equal(k('z', { metaKey: true }), null);
  assert.equal(k('x'), null);
});

test('a menu event naming no editor command does nothing', () => {
  assert.equal(menuCommand({ command: 'format_disk' }), null);
  assert.equal(menuCommand({}), null);
  assert.equal(menuCommand(null), null);
});
