import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  bannerFor,
  chip,
  endedText,
  phoneOf,
  phoneOptions,
  phoneStatus,
  phoneValue,
  savedText,
  waitingFor,
} from '../src/lib/capture.ts';
import type { LinkCapture } from '../src/lib/appinfo.ts';

const phones = [
  { id: 'a', name: 'Ada’s iPhone', online: true, capture: 'mc' },
  { id: 'b', name: 'Old iPhone', online: true, capture: 'm' },
  { id: 'c', name: 'Away iPhone', online: false, capture: 'mc' },
  { id: 'd', name: 'Plain iPhone', online: true, capture: null },
];

function cap(over: Partial<LinkCapture>): LinkCapture {
  return {
    device: 'a',
    name: 'Ada’s iPhone',
    session: '5f1c2a9e0b7d4c31',
    mic: true,
    camera: 'front',
    project_dir: '/L/rec.sc',
    stage: 'recording',
    connected: true,
    phone: { device: 'a', connected: true, ready: true, state: 'recording' },
    ended: null,
    error: null,
    done_bytes: 0,
    total_bytes: null,
    ...over,
  };
}

test('the menus list phones offering the role, and the chosen one', () => {
  assert.deepEqual(phoneOptions(phones, 'camera', null), [{ id: 'a', label: 'Ada’s iPhone (simple-capture)' }]);
  assert.deepEqual(
    phoneOptions(phones, 'mic', null).map((p) => p.id),
    ['a', 'b'],
  );
  assert.deepEqual(
    phoneOptions(phones, 'camera', 'c').map((p) => p.id),
    ['a', 'c'],
    'the chosen phone stays listed while away',
  );
  assert.equal(phoneValue('a'), 'phone:a');
  assert.equal(phoneOf('phone:a'), 'a');
  assert.equal(phoneOf('FaceTime HD Camera'), null);
  assert.equal(phoneOf(null), null);
});

test('the status line says ready with the lens, or what to do on the phone', () => {
  const ready = { device: 'a', connected: true, ready: true, mic: true, camera: 'back' };
  assert.deepEqual(phoneStatus(ready, 'Ada’s iPhone', 'camera'), { ready: true, text: 'Ready · back camera' });
  assert.deepEqual(phoneStatus(ready, 'Ada’s iPhone', 'mic'), { ready: true, text: 'Ready' });
  assert.deepEqual(phoneStatus({ ...ready, camera: null }, 'Ada’s iPhone', 'camera'), {
    ready: false,
    text: 'Open simple-capture on Ada’s iPhone and choose Camera for Mac',
  });
  assert.equal(phoneStatus(undefined, 'Ada’s iPhone', 'mic').text, 'Open simple-capture on Ada’s iPhone and choose Mic for Mac');
  assert.equal(phoneStatus({ ...ready, connected: false }, 'Ada’s iPhone', 'mic').ready, false);
});

test('the bar chip is green, amber while away, red once the phone stopped', () => {
  assert.equal(chip(cap({}))?.tone, 'ok');
  assert.equal(chip(cap({ connected: false }))?.tone, 'away');
  assert.equal(chip(cap({ connected: false }))?.text, 'Ada’s iPhone can’t be reached; it keeps recording');
  const call = chip(cap({ ended: 'interrupted:call', phone: { device: 'a', connected: true, state: 'finished' } }));
  assert.deepEqual(call, { tone: 'stopped', text: 'Ada’s iPhone stopped: a phone call' });
  assert.equal(chip(cap({ stage: 'failed', error: 'Ada’s iPhone is out of space.' }))?.text, 'Ada’s iPhone is out of space.');
  assert.equal(chip(cap({ stage: 'merged' })), null);
  assert.equal(endedText('mac_lost'), 'lost this Mac');
  assert.equal(endedText('interrupted:locked'), 'the phone was locked');
});

test('the Saved window and the editor follow the recording’s phones', () => {
  const all = { captures: [cap({ stage: 'pulling' }), cap({ project_dir: '/L/other.sc', stage: 'pulled' })] };
  const here = waitingFor(all, '/L/rec.sc');
  assert.equal(here.length, 1);
  assert.equal(savedText(here), 'Adding Ada’s iPhone’s recording…');
  assert.deepEqual(bannerFor(here), { text: 'Adding Ada’s iPhone’s recording…', reload: false });
  assert.deepEqual(bannerFor(waitingFor(all, '/L/other.sc')), { text: 'Ada’s iPhone’s recording is ready', reload: true });
  assert.equal(bannerFor(waitingFor({ captures: [cap({ stage: 'merged' })] }, '/L/rec.sc')), null);
  assert.deepEqual(bannerFor([cap({ stage: 'failed', error: 'Ada’s iPhone’s recording could not be added: x' })]), {
    text: 'Ada’s iPhone’s recording could not be added: x',
    reload: false,
  });
  assert.equal(savedText([cap({ stage: 'failed' })]), null);
  assert.deepEqual(waitingFor(null, '/L/rec.sc'), []);
});
