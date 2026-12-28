import { CAMERA_SIZE_MAX, CAMERA_SIZE_MIN, CAMERA_ZOOM_MAX, clampCenter, ratio, shapeSize, snapCenter, type Ratio } from './geometry.ts';
import type { CameraKey, CameraShape, SizePx } from './types.ts';

export const CAMERA_SHAPES: { value: CameraShape; label: string; title: string }[] = [
  { value: 'circle', label: '●', title: 'Circle' },
  { value: 'rounded', label: '▢', title: 'Rounded square' },
  { value: 'square', label: '■', title: 'Square' },
  { value: 'rect_16_9', label: '16:9', title: 'Wide' },
  { value: 'rect_4_3', label: '4:3', title: '4:3' },
  { value: 'rect_3_4', label: '3:4', title: '3:4' },
  { value: 'rect_9_16', label: '9:16', title: 'Tall' },
];

export function shapeAspect(shape: CameraShape): Ratio {
  switch (shape) {
    case 'rect_4_3':
      return ratio(4, 3);
    case 'rect_16_9':
      return ratio(16, 9);
    case 'rect_3_4':
      return ratio(3, 4);
    case 'rect_9_16':
      return ratio(9, 16);
    default:
      return ratio(1, 1);
  }
}

/** Rounded square's corners when first picked; the same as the app's default placement. */
export const ROUNDED_RADIUS = 0.35;

/** The key change for picking `shape`: Rounded gets rounded corners if it had none, Square none. */
export function shapeChange(k: CameraKey, shape: CameraShape): Partial<CameraKey> {
  if (shape === 'rounded' && k.corner_radius === 0) return { shape, corner_radius: ROUNDED_RADIUS };
  if (shape === 'square') return { shape, corner_radius: 0 };
  return { shape };
}

export function dragCamera(start: CameraKey, corner: [number, number] | null, dx: number, dy: number, shown: SizePx, canvasPx: SizePx): Pick<CameraKey, 'center_norm' | 'size_norm'> {
  const aspect = shapeAspect(start.shape);
  const { center_norm: at, size_norm } = start;
  if (!corner) {
    const to = { x: at.x + dx / shown.w, y: at.y + dy / shown.h };
    return { size_norm, center_norm: snapCenter(canvasPx, aspect, size_norm, to, (12 * canvasPx.w) / shown.w) };
  }
  const box = shapeSize(Math.min(shown.w, shown.h) * size_norm, aspect);
  const grown = size_norm * Math.max(1 + (dx * corner[0]) / box.w + (dy * corner[1]) / box.h, 0.05);
  const size = Math.min(Math.max(grown, CAMERA_SIZE_MIN), CAMERA_SIZE_MAX);
  return { size_norm: size, center_norm: clampCenter(canvasPx, aspect, size, at) };
}

export const wheelZoom = (zoom: number, deltaY: number): number => Math.min(Math.max(zoom * Math.exp(-deltaY / 400), 1), CAMERA_ZOOM_MAX);
