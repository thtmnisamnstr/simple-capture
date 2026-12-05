import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { IMPORT_VIDEO, appApi, droppable, importFailedText, importProgressText, type Library } from '../src/lib/appinfo.ts';
import { mockInvoke } from '../src/lib/mock.ts';

test('the Library offers "Import Video…" on the Mac and shows the import with Cancel', () => {
  const src = readFileSync(new URL('../src/routes/Library.svelte', import.meta.url), 'utf8');
  assert.equal(IMPORT_VIDEO, 'Import Video…');
  assert.match(src, /\{#if mac\}<button class="add"[^\n]*onclick=\{importVideo\}>[^\n]*\{IMPORT_VIDEO\}<\/button>\{\/if\}/);
  assert.match(src, /onEvent\('video-import'/);
  assert.match(src, /appApi\.cancelImportVideo\(\)[^\n]*aria-label="Cancel the import"/);
  assert.match(src, /onEvent\('tauri:\/\/drag-enter'/);
  const menu = readFileSync(new URL('../../app/src/appmenu.rs', import.meta.url), 'utf8');
  assert.match(menu, /item\("app:import_video", "Import Video…"/);
});

test('import progress and failures read plainly', () => {
  assert.equal(importProgressText({ name: 'Demo.mov', fraction: 0.456, waiting: 0 }), 'Preparing “Demo.mov”… 46%');
  assert.equal(importProgressText({ name: 'Demo.mov', fraction: 2, waiting: 2 }), 'Preparing “Demo.mov”… 100% · 2 more waiting');
  assert.equal(importProgressText({}), 'Preparing the clip… 0%');
  assert.equal(importFailedText({ name: 'a.mp4', error: 'This video can’t be read.' }), '“a.mp4”: This video can’t be read.');
  assert.equal(importFailedText({}), 'The clip could not be imported.');
});

test('videos and projects can be dropped on the Library; other files cannot', () => {
  for (const p of ['/x/a.mp4', '/x/B.MOV', '/x/c.m4v', '/x/Demo.sc', '/x/Demo.sc/']) assert.ok(droppable(p), p);
  for (const p of ['/x/a.gif', '/x/notes.txt', '/x/mov']) assert.ok(!droppable(p), p);
});

test('the mock imports a video as a new Library project', async () => {
  const before = (await mockInvoke<Library>('app', { action: 'library' })).items.length;
  assert.deepEqual(await appApi.importVideo(), { started: true });
  const after = await mockInvoke<Library>('app', { action: 'library' });
  assert.equal(after.items.length, before + 1);
  assert.ok(after.items.some((i) => i.title === 'Team demo'));
  assert.equal(await appApi.cancelImportVideo(), null);
});
