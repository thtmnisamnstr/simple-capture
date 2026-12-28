import { test } from 'node:test';
import assert from 'node:assert/strict';

import { hostOs, kbd, projectUrl, revealLabel } from '../src/lib/format.ts';

test('reveal label follows the host OS', () => {
  assert.equal(revealLabel(hostOs('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')), 'Show in Finder');
  assert.equal(revealLabel(hostOs('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')), 'Show in Explorer');
  assert.equal(revealLabel(hostOs('Mozilla/5.0 (X11; Linux x86_64)')), 'Show in Files');
});

test('shortcut labels keep ⌘ on macOS and say Ctrl elsewhere', () => {
  assert.equal(kbd('⌘Z', 'macos'), '⌘Z');
  assert.equal(kbd('⇧⌘Z', 'macos'), '⇧⌘Z');
  assert.equal(kbd('⌘E', 'linux'), 'Ctrl+E');
  assert.equal(kbd('⇧⌘Z', 'windows'), 'Ctrl+Shift+Z');
});

test('two projects never share the address of a picture', () => {
  const at = (dir: string, ua = 'Macintosh') => projectUrl(dir, 'thumb/1000/3.png', ua);
  assert.equal(at('/v/A & B.sc'), 'sc://thumb/1000/3.png?of=%2Fv%2FA%20%26%20B.sc');
  assert.equal(at('C:\\v\\a.sc', 'Windows NT'), 'http://sc.localhost/thumb/1000/3.png?of=C%3A%5Cv%5Ca.sc');
  assert.notEqual(at('/v/a.sc'), at('/v/b.sc'));
});

test('library posters and dates', async () => {
  const { posterUrl, whenLabel, folderName } = await import('../src/lib/appinfo.ts');
  assert.equal(posterUrl('/Users/x/Movies/simple-capture/2026-11-21 10.47.00 Recording.sc', 'Macintosh'), 'sc://poster/2026-11-21%2010.47.00%20Recording.sc.png');
  assert.equal(posterUrl('C:\\Videos\\simple-capture\\a.sc', 'Windows NT'), 'http://sc.localhost/poster/a.sc.png');
  assert.equal(folderName('/a/b/c.sc/'), 'c.sc');
  const now = new Date(2026, 10, 21, 12, 0);
  assert.match(whenLabel(new Date(2026, 10, 21, 9, 5).toISOString(), now), /^Today /);
  assert.match(whenLabel(new Date(2026, 10, 20, 9, 5).toISOString(), now), /^Yesterday /);
  assert.match(whenLabel(new Date(2026, 9, 3, 9, 5).toISOString(), now), /2026/);
});
