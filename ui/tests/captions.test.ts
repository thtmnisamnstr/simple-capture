import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  ABOUT,
  CAPTIONS_BUTTON,
  DOWNLOAD,
  GENERATE,
  REGENERATE,
  UNSUPPORTED,
  captionsApi,
  captionsError,
  defaultLocale,
  generateAndApply,
  madeText,
  regenerate,
  removedText,
  stageText,
  summaryText,
  type CaptionsProgress,
  autoText,
} from '../src/lib/captions.ts';
import { busListen } from '../src/lib/bus.ts';
import { editor } from '../src/lib/editor.ts';

const captionItems = (doc: { text: Record<string, unknown>[] } | undefined) => (doc?.text ?? []).filter((t) => 'caption' in t);

test('the wording matches the iPhone and iPad app', () => {
  assert.equal(UNSUPPORTED, 'Captions need macOS 26 or later.');
  assert.equal(DOWNLOAD, 'Download from Apple');
  assert.equal(GENERATE, 'Generate Captions');
  assert.equal(REGENERATE, 'Regenerate');
  assert.match(ABOUT, /never leaves it/);
  assert.equal(stageText({ stage: 'recognizing' }), 'Recognizing speech on this Mac…');
  assert.equal(stageText({ stage: 'downloading', fraction: 0.42 }), 'Downloading from Apple… 42 %');
  assert.equal(stageText('placing'), 'Placing captions…');
  assert.equal(madeText(0), 'No speech was found.');
  assert.equal(madeText(1), 'Made 1 caption.');
  assert.equal(madeText(7), 'Made 7 captions.');
  assert.equal(removedText(2), 'Removed 2 captions.');
  assert.equal(summaryText(0, null), 'No captions yet.');
  assert.equal(summaryText(2, null), '2 captions. Edit or restyle them with the Text tool.');
  assert.equal(captionsError(new Error("Captions aren't available in en-US."), ''), "Captions aren't available in en-US.");
});

test('the language defaults to the stored one, then this Mac’s, then en-US', () => {
  const ids = ['de-DE', 'en-GB', 'en-US', 'fr-FR'];
  assert.equal(defaultLocale('fr-FR', ids, 'en-US'), 'fr-FR');
  assert.equal(defaultLocale(null, ids, 'de-DE'), 'de-DE');
  assert.equal(defaultLocale(null, ids, 'en-AU'), 'en-GB');
  assert.equal(defaultLocale(null, ids, 'ja-JP'), 'en-US');
  assert.equal(defaultLocale(null, ['fr-FR'], 'ja-JP'), 'fr-FR');
  assert.equal(defaultLocale('it-IT', [], 'en-US'), 'it-IT');
});

test('speech is recognized on the Mac only, other systems caption typed speech, and the model downloads only from its button', () => {
  const ed = readFileSync(new URL('../src/routes/Editor.svelte', import.meta.url), 'utf8');
  assert.match(ed, /\{#if mac \|\| hasSpeech\}<button[^\n]*\{CAPTIONS_BUTTON\}<\/button>\{\/if\}/);
  assert.match(ed, /const hasSpeech = \$derived\(sounds\.some\(\(s\) => speechOf\(/);
  assert.match(ed, /const mac = hostOs\(\) === 'macos'/);
  assert.match(ed, /<CaptionsPanel \{revision\} onupdate=\{absorb\}/);
  assert.equal(CAPTIONS_BUTTON, 'Captions…');
  const panel = readFileSync(new URL('../src/components/editor/CaptionsPanel.svelte', import.meta.url), 'utf8');
  assert.equal(panel.match(/captionsApi\.download\(/g)?.length, 1, 'one download call');
  assert.match(panel, /const recognizes = hostOs\(\) === 'macos'/);
  assert.match(panel, /const available = \$derived\(recognizes && /);
  assert.match(panel, /function download\(\)/);
  assert.match(panel, /<button onclick=\{download\} disabled=\{busy\}>\{DOWNLOAD\}<\/button>/);
  for (const banned of ['openPermissionSettings', 'open_permission_settings', 'set_focus', 'setFocus', 'x-apple.systempreferences', 'fetch(']) {
    assert.ok(!panel.includes(banned), `the panel never uses ${banned}`);
  }
});

test('mock captions: download, generate, apply, edit keeps the key, regenerate, remove', async () => {
  const stages: string[] = [];
  const off = busListen('captions-progress', (p) => stages.push((p as CaptionsProgress).stage));
  let st = await captionsApi.status();
  assert.equal(st.available, true);
  assert.equal(st.track, 'mic');
  assert.equal(st.count, 0);
  const langs = await captionsApi.locales();
  assert.equal(langs.supported, true);
  assert.equal(langs.locales?.find((l) => l.id === 'fr-FR')?.installed, false);

  await assert.rejects(captionsApi.generate('fr-FR'), /Download it from Apple first/);
  const dl = await captionsApi.download('fr-FR');
  assert.equal(dl.ok, true);
  assert.equal((await captionsApi.locales()).locales?.find((l) => l.id === 'fr-FR')?.installed, true);

  const applied = await generateAndApply('fr-FR');
  assert.equal(applied.count, 2);
  assert.equal(applied.locale, 'fr-FR');
  assert.deepEqual(stages, ['downloading', 'downloading', 'downloading', 'reading', 'recognizing']);
  const caps = captionItems(applied.doc as unknown as { text: Record<string, unknown>[] });
  assert.equal(caps.length, 2);
  assert.equal(caps[0].content, 'Hi, this is the demo.');
  st = await captionsApi.status();
  assert.equal(st.count, 2);
  assert.deepEqual(st.cached, ['fr-FR']);
  assert.equal(st.regenerate, false);

  const edited = { ...caps[0], content: 'Hi, this is our demo.' };
  const u = await editor.edit({ op: 'upsert_text', item: edited } as never);
  const kept = captionItems(u.doc as unknown as { text: Record<string, unknown>[] }).find((t) => t.content === 'Hi, this is our demo.');
  assert.ok(kept && 'caption' in kept, 'editing the text keeps its caption key');

  const again = await regenerate('fr-FR', st);
  assert.equal(again.count, 2, 'regenerate replaces, from the saved transcript');
  assert.equal(stages.length, 5, 'no recognizing for a saved transcript');

  const removed = await captionsApi.remove();
  assert.equal(removed.removed, 2);
  assert.equal(captionItems(removed.doc as unknown as { text: Record<string, unknown>[] }).length, 0);
  assert.equal((await captionsApi.status()).count, 0);
  off();
});

test('captions for a new recording say what happens and stay quiet without speech', () => {
  const project_dir = '/r.sc';
  assert.equal(autoText({ state: 'making', project_dir }), 'Making captions…');
  assert.equal(autoText({ state: 'done', project_dir, count: 12 }), 'Made 12 captions.');
  assert.equal(autoText({ state: 'done', project_dir, count: 0 }), null);
  assert.equal(autoText({ state: 'failed', project_dir, error: 'No model.' }), 'Captions could not be made. No model.');
});

test('the switch for new recordings remembers its language', async () => {
  await captionsApi.auto('en-US');
  assert.equal((await captionsApi.locales()).auto, 'en-US');
  await captionsApi.auto(null);
  assert.equal((await captionsApi.locales()).auto, null);
});
