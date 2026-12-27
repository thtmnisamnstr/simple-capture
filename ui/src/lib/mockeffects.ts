// The mock's own copies of the edits that change how a clip, the camera, captions or the cover look.

import { cropOf, fitted, rampMean, turnedSize, type Crop } from './effects.ts';
import type { CameraOverlay, Clip, Doc, EditOp } from './editor.ts';
import type { Size } from './geometry.ts';
import { CAPTION_LOOKS } from './looks.ts';
import { keysFrom } from './motion.ts';
import type { PictureMap } from './placed.ts';

export const MOCK_STICKERS = [
  { group: 'Stickers', items: [{ id: 'subscribe', name: 'Subscribe', words: 'button follow' }, { id: 'arrow-curved', name: 'Curved Arrow', words: 'point' }] },
  { group: 'Smileys and People', items: ['😀 grinning face happy', '😂 tears of joy laugh', '😍 heart eyes love', '🤔 thinking hmm', '👍 thumbs up yes', '👏 clapping hands bravo'].map(emoji) },
  { group: 'Objects', items: ['🔥 fire hot', '🎉 party popper celebrate', '💡 light bulb idea', '🚀 rocket launch'].map(emoji) },
];

function emoji(line: string) {
  const [id, ...words] = line.split(' ');
  return { id, name: words.join(' '), words: words.join(' ') };
}

export function mockEffect(doc: Doc, op: EditOp): boolean {
  const clips = (ids: string[], change: (c: Clip) => void) => doc.edl.clips.filter((c) => ids.includes(c.id)).forEach(change);
  const camera = (id: string, change: (o: CameraOverlay) => void) => doc.camera_layout.overlays.filter((o) => o.id === id).forEach(change);
  switch (op.op) {
    case 'several':
      op.ops.forEach((o) => mockEffect(doc, o));
      return true;
    case 'set_speed':
      clips(op.ids, (c) => Object.assign(c, { speed: op.speed, ramp: null }));
      return true;
    case 'set_ramp':
      clips(op.ids, (c) => Object.assign(c, { ramp: op.ramp, speed: op.ramp ? { num: Math.round(rampMean(op.ramp) * 1000), den: 1000 } : c.speed }));
      return true;
    case 'set_reversed':
      clips(op.ids, (c) => (c.reversed = op.reversed));
      return true;
    case 'set_crop':
      clips(op.ids, (c) => (c.crop = op.crop));
      return true;
    case 'set_look':
      clips(op.ids, (c) => (c.look = op.look));
      return true;
    case 'set_cutout':
      clips(op.ids, (c) => (c.cutout = op.cutout));
      return true;
    case 'set_camera_look':
      camera(op.overlay_id, (o) => (o.look = op.look));
      return true;
    case 'set_camera_cutout':
      camera(op.overlay_id, (o) => (o.cutout = op.cutout));
      return true;
    case 'set_camera_turn':
      camera(op.overlay_id, (o) => (o.quarter_turns = op.quarter_turns));
      return true;
    case 'set_voice_effect':
      doc.audio_mix[op.track_id] = { ...(doc.audio_mix[op.track_id] ?? { gain_db: 0, muted: false }), effect: op.effect };
      return true;
    case 'set_cover':
      doc.output.cover = op.cover;
      return true;
    case 'set_caption_look': {
      const texts = doc.text as unknown as { id: string; style: unknown; caption?: unknown }[];
      const like = texts.find((t) => t.id === op.like);
      const look = like ? { id: 'own', style: like.style } : CAPTION_LOOKS.find((l) => l.id === op.id);
      if (!look) throw new Error('captions have no such look');
      for (const t of texts) if (t.caption) t.style = JSON.parse(JSON.stringify(look.style));
      const out = doc.output as { captions?: Record<string, unknown> };
      if (out.captions) out.captions.look = { id: look.id };
      return true;
    }
    case 'split_picture': {
      const p = doc.pictures?.find((x) => x.id === op.id);
      if (!p || op.at_tl_ns <= p.start_tl_ns || op.at_tl_ns >= p.end_tl_ns) throw new Error('move the playhead onto the picture to split it');
      doc.pictures!.push({ ...p, id: `${p.id}-b`, start_tl_ns: op.at_tl_ns, motion: keysFrom(p.motion ?? [], op.at_tl_ns - p.start_tl_ns) });
      p.end_tl_ns = op.at_tl_ns;
      return true;
    }
  }
  return false;
}

/** Where a picture of `size`, cropped by `crop`, lies when what is left of it fits into `box`. */
export function mockMap(crop: Crop | null | undefined, size: Size, box: { x: number; y: number; w: number; h: number }): { map: PictureMap; screen: typeof box } {
  const c = cropOf(crop);
  const t = turnedSize(c, size);
  const r = fitted(c, size);
  const k = Math.min(box.w / (r.w * t.w), box.h / (r.h * t.h));
  const [w, h] = [r.w * t.w * k, r.h * t.h * k];
  const screen = { x: box.x + (box.w - w) / 2, y: box.y + (box.h - h) / 2, w, h };
  const q = (c.quarter_turns * Math.PI) / 2;
  const a = (c.angle_deg * Math.PI) / 180;
  const at = (x: number, y: number): [number, number] => {
    const [dx, dy] = [(x - 0.5) * size.w, (y - 0.5) * size.h];
    const [tx, ty] = [(dx * Math.cos(q) - dy * Math.sin(q)) * (c.flip ? -1 : 1), dx * Math.sin(q) + dy * Math.cos(q)];
    const [sx, sy] = [tx * Math.cos(a) - ty * Math.sin(a) + t.w / 2, tx * Math.sin(a) + ty * Math.cos(a) + t.h / 2];
    return [screen.x + (sx - r.x * t.w) * k, screen.y + (sy - r.y * t.h) * k];
  };
  const [o, x, y] = [at(0, 0), at(1, 0), at(0, 1)];
  return { map: [x[0] - o[0], x[1] - o[1], y[0] - o[0], y[1] - o[1], o[0], o[1]], screen };
}
