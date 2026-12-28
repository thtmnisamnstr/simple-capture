import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { Sound } from '../src/lib/editor.ts';
import {
  askedOf, captionsText, cleanAsked, emptyAsked, heardAt, leftOutText, lookText, overrunText, sayText, wordsIn, type Speech,
} from '../src/lib/speech.ts';

const S = 1e9;
const word = (from: number, to: number, text: string) => ({ start_ns: from * S, end_ns: to * S, text });
const speech: Speech = {
  text: 'One two. Three.', voice: 'af_heart', speed: 1,
  lines: [
    { start_ns: 0, end_ns: 1 * S, words: [word(0.1, 0.4, 'One'), word(0.6, 0.9, 'two.')] },
    { start_ns: 1.2 * S, end_ns: 2 * S, ends_paragraph: true, words: [word(1.3, 1.9, 'Three.')] },
  ],
};
const sound = (over: Partial<Sound> = {}): Sound => ({ id: 's', track_id: 't', start_tl_ns: 5 * S, src_in_ns: 0, src_out_ns: 1 * S, ...over });

test('a sound shows the words it plays, and where the file can be cut before each', () => {
  assert.equal(sayText(wordsIn(speech, sound())), 'One two.');
  assert.deepEqual(wordsIn(speech, sound()).map((w) => w.cut_ns), [0, 0.5 * S]);
  assert.equal(sayText(wordsIn(speech, sound({ src_in_ns: 0.5 * S }))), 'two.');
  assert.equal(sayText(wordsIn(speech, sound({ src_in_ns: 1.2 * S, src_out_ns: 2 * S }))), 'Three.');
});

test('a word is heard where its sound was put, faster when the sound is', () => {
  assert.equal(heardAt(sound(), 0.6 * S), 5.6 * S);
  assert.equal(heardAt(sound({ speed: { num: 2, den: 1 } }), 0.6 * S), 5.3 * S);
  assert.equal(heardAt(sound({ src_in_ns: 0.5 * S }), 0.6 * S), 5.1 * S);
});

test('the text says how much there is, what is left out and what runs past the end', () => {
  const lines = [{ text: 'One.', ends_paragraph: true }];
  assert.equal(lookText({ lines: [], guessed: [], left_out: [], seconds: 0 }), 'Nothing to say yet.');
  assert.equal(lookText({ lines, guessed: [], left_out: [], seconds: 0.2 }), '1 sentence, about 1 s');
  assert.equal(lookText({ lines: [...lines, ...lines], guessed: [], left_out: [], seconds: 75.4 }), '2 sentences, about 1 min 15 s');
  assert.match(leftOutText(['你好']), /^“你好” isn’t/);
  assert.equal(overrunText(10 * S, 10 * S), null);
  assert.match(overrunText(12.5 * S, 10 * S)!, /for 2\.5 s after/);
  assert.equal(captionsText({ words: 3, count: 0, stale: false }), 'No captions from the text yet.');
  assert.equal(captionsText({ words: 3, count: 2, stale: true }), 'The speech changed since its captions were made.');
});

test('what is asked for leaves out half-filled rows and starts from what was said', () => {
  const a = { ...emptyAsked(), text: 'Hi', say_as: [{ word: ' nginx ', say: ' engine x ' }, { word: 'x', say: ' ' }] };
  assert.deepEqual(cleanAsked(a).say_as, [{ word: 'nginx', say: 'engine x' }]);
  const from = askedOf({ ...speech, say_as: [{ word: 'a', say: 'b' }] });
  assert.deepEqual(from, { text: speech.text, voice: 'af_heart', speed: 1, say_as: [{ word: 'a', say: 'b' }] });
});
