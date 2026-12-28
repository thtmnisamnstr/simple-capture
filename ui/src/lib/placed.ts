// Where the recorded picture lies on the preview: turned, mirrored, straightened, cropped and
// zoomed (the engine's `Placed::to_canvas`).

import type { PointF } from './types.ts';

/** x' = a·x + c·y + e and y' = b·x + d·y + f, for x and y as fractions of the recorded picture. */
export type PictureMap = [number, number, number, number, number, number];

export const mapOf = (screen: { x: number; y: number; w: number; h: number }): PictureMap => [screen.w, 0, 0, screen.h, screen.x, screen.y];

export const usable = ([a, b, c, d]: PictureMap): boolean => Math.abs(a * d - b * c) > 1e-6;

/** What a move of `dx, dy` on the preview is on the picture. */
export function across([a, b, c, d]: PictureMap, dx: number, dy: number): PointF {
  const det = a * d - b * c;
  return { x: (d * dx - c * dy) / det, y: (a * dy - b * dx) / det };
}

export const onPicture = (m: PictureMap, x: number, y: number): PointF => across(m, x - m[4], y - m[5]);

/** The picture as a box with its real width and height, and the CSS that puts it in place. */
export function pictureBox([a, b, c, d, e, f]: PictureMap): { w: number; h: number; css: string } {
  const [w, h] = [Math.hypot(a, b), Math.hypot(c, d)];
  return { w, h, css: `matrix(${a / w}, ${b / w}, ${c / h}, ${d / h}, ${e}, ${f})` };
}

/** The box around `r` (fractions of the picture) on the preview. */
export function boundsOf([a, b, c, d, e, f]: PictureMap, r: { x: number; y: number; w: number; h: number }): { x: number; y: number; w: number; h: number } {
  const at = [[r.x, r.y], [r.x + r.w, r.y], [r.x, r.y + r.h], [r.x + r.w, r.y + r.h]].map(([x, y]) => [a * x + c * y + e, b * x + d * y + f]);
  const [xs, ys] = [at.map((p) => p[0]), at.map((p) => p[1])];
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

/** How far the picture leans from the nearest quarter turn, in degrees. */
export function leanOf([a, b]: PictureMap): number {
  const deg = (Math.atan2(b, a) * 180) / Math.PI;
  return deg - Math.round(deg / 90) * 90;
}
