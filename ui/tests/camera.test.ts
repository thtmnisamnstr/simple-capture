import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { CAMERA_SIZE_MAX, CAMERA_SIZE_MIN, CAMERA_ZOOM_MAX, cameraRects, cornerCenter, ratio, snapCenter, type Corner } from '../src/lib/geometry.ts';
import { ROUNDED_RADIUS, dragCamera, shapeChange, wheelZoom } from '../src/lib/camera.ts';
import type { CameraKey } from '../src/lib/types.ts';

const cases = JSON.parse(readFileSync(new URL('../../crates/geometry/tests/camera_cases.json', import.meta.url), 'utf8'));
const size = ([w, h]: number[]) => ({ w, h });
const pt = ([x, y]: number[]) => ({ x, y });
const close = (a: number, b: number) => Math.abs(a - b) <= 1e-9 * Math.max(Math.abs(b), 1);
const closeRect = (r: { x: number; y: number; w: number; h: number }, [x, y, w, h]: number[]) =>
  close(r.x, x) && close(r.y, y) && close(r.w, w) && close(r.h, h);

test('cameraRects matches the shared Rust cases', () => {
  for (const c of cases.rects) {
    const p = c.pose;
    const r = cameraRects(size(c.canvas), size(c.camera), ratio(c.aspect[0], c.aspect[1]), {
      center: pt(p.center), size: p.size, zoom: p.zoom, pan: pt(p.pan), radius: p.radius,
    });
    assert.ok(closeRect(r.dst, c.dst), `${c.name}: dst ${JSON.stringify(r.dst)}`);
    assert.ok(closeRect(r.src, c.src), `${c.name}: src ${JSON.stringify(r.src)}`);
    assert.ok(close(r.radius_px, c.radius_px), `${c.name}: radius ${r.radius_px}`);
  }
});

test('corner presets and snapping match the shared Rust cases', () => {
  for (const c of cases.corners) {
    const got = cornerCenter(size(c.canvas), ratio(c.aspect[0], c.aspect[1]), c.size, c.corner as Corner);
    assert.ok(close(got.x, c.center[0]) && close(got.y, c.center[1]), JSON.stringify(got));
  }
  for (const c of cases.snaps) {
    const got = snapCenter(size(c.canvas), ratio(c.aspect[0], c.aspect[1]), c.size, pt(c.center), c.threshold_px);
    assert.ok(close(got.x, c.snapped[0]) && close(got.y, c.snapped[1]), `${c.name}: ${JSON.stringify(got)}`);
  }
});

test('picking Rounded gives it corners; Square drops them; others keep the radius', () => {
  const base = { corner_radius: 0 } as CameraKey;
  assert.deepEqual(shapeChange(base, 'rounded'), { shape: 'rounded', corner_radius: ROUNDED_RADIUS });
  assert.deepEqual(shapeChange({ ...base, corner_radius: 0.6 }, 'rounded'), { shape: 'rounded' });
  assert.deepEqual(shapeChange({ ...base, corner_radius: 0.6 }, 'square'), { shape: 'square', corner_radius: 0 });
  assert.deepEqual(shapeChange(base, 'rect_16_9'), { shape: 'rect_16_9' });
});

test('dragging the camera moves it, and dragging a corner resizes it, within the picture', () => {
  const key = { shape: 'square', center_norm: { x: 0.4, y: 0.4 }, size_norm: 0.2 } as CameraKey;
  const shown = { w: 960, h: 540 };
  const canvas = { w: 1920, h: 1080 };
  const drag = (corner: [number, number] | null, dx: number, dy: number) => dragCamera(key, corner, dx, dy, shown, canvas);

  const moved = drag(null, 96, 27);
  assert.ok(close(moved.center_norm.x, 0.5) && close(moved.center_norm.y, 0.45), JSON.stringify(moved));
  assert.equal(moved.size_norm, 0.2);
  const out = drag(null, 5000, 5000);
  assert.ok(out.center_norm.x < 1 && out.center_norm.y < 1);

  const grown = drag([1, 1], 27, 27);
  assert.ok(close(grown.size_norm, 0.3), JSON.stringify(grown));
  assert.deepEqual(grown.center_norm, key.center_norm);
  assert.ok(close(drag([-1, -1], 27, 27).size_norm, 0.1), 'the opposite corner shrinks it');
  assert.equal(drag([1, 1], 5000, 5000).size_norm, CAMERA_SIZE_MAX);
  assert.equal(drag([1, 1], -5000, -5000).size_norm, CAMERA_SIZE_MIN);
});

test('the wheel zooms the camera between 1 and its most', () => {
  assert.equal(wheelZoom(1, 400), 1);
  assert.ok(close(wheelZoom(1, -400), Math.min(Math.E, CAMERA_ZOOM_MAX)));
  assert.equal(wheelZoom(2, -100000), CAMERA_ZOOM_MAX);
});
