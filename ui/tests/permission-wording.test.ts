import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const SRC = join(import.meta.dirname, '../src');
const ASKS = [
  /\bAllow(…|\.\.\.|<)/,
  /\bpress Allow\b/i,
  /\b(Allow|Grant|Enable|Turn on|Give)\b[^.<'"`]{0,40}\b(Screen Recording|camera|microphone|Local Network|access|permission|simple-capture)\b/i,
];

const asks = (text: string) => ASKS.some((re) => re.test(text));

// App Review guideline 5.1.1(iv), ADR-095.
test('no screen tells people to allow a permission', () => {
  const files = readdirSync(SRC, { recursive: true, encoding: 'utf8' }).filter((f) => /\.(svelte|ts)$/.test(f));
  assert.ok(files.length > 20);
  const found = files.flatMap((f) =>
    readFileSync(join(SRC, f), 'utf8')
      .split('\n')
      .flatMap((line, i) => (asks(line) && !/^\s*(\/\/|\*)/.test(line) ? [`${f}:${i + 1}: ${line.trim()}`] : [])),
  );
  assert.deepEqual(found, []);
});

test('the check catches the wording App Review rejected', () => {
  assert.ok(asks("{busy === row.kind ? 'Waiting…' : 'Allow…'}"));
  assert.ok(asks('only asks when you press Allow.'));
  assert.ok(asks('Allow Screen Recording to list windows and apps.'));
  assert.ok(asks("'Allow the camera first'"));
  assert.ok(asks('Grant Screen Recording to pick windows'));
  assert.ok(!asks('<span class="glabel">Allow upscaling</span>'));
  assert.ok(!asks('Listing windows and apps needs Screen Recording permission.'));
});

test('asking for a permission never opens System Settings by itself', () => {
  const src = readFileSync(join(SRC, 'routes/Onboarding.svelte'), 'utf8');
  const request = src.slice(src.indexOf('async function request('), src.indexOf('async function openSettings('));
  assert.ok(request.includes('api.requestPermission(kind)'));
  assert.ok(!request.includes('openPermissionSettings'));
  assert.match(src, /'Waiting…' : 'Continue'/);
});
