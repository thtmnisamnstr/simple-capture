export type Format = 'mp4' | 'webm' | 'gif' | 'mov' | 'webp';
type VideoCodec = 'h264' | 'hevc' | 'av1' | 'vp9' | 'vp8' | 'prores' | 'gif' | 'webp';
type AudioCodec = 'aac' | 'opus' | 'flac' | 'alac' | 'vorbis' | 'pcm' | 'none';
export type Quality =
  | { tier: 'small' | 'balanced' | 'high' }
  | { tier: 'custom'; crf: number | null; kbps: number | null }
  | { tier: 'target_size'; mb: number };
type SizeChoice =
  | { kind: 'original' }
  | { kind: 'class' | 'width' | 'height' | 'long'; value: number };
export type Loop = { kind: 'forever' | 'once' } | { kind: 'times'; times: number };

export interface ExportSettings {
  format: Format;
  video: VideoCodec;
  audio: AudioCodec;
  encoder: 'best' | 'fast';
  quality: Quality;
  fps: number;
  size: SizeChoice;
  upscale: boolean;
  gif: { mode: 'gifski' | 'palette'; quality: number; motion_quality: number; lossy: number; colors: number; dither: boolean; repeat: Loop };
  out_dir: string | null;
  name: string;
  audio_kbps?: number | null;
  /** A folder with the screen, the camera and each sound as files of their own (ADR-125). */
  separate?: boolean;
  /** The chosen cover as a JPEG beside the video. */
  cover_file?: boolean;
  max_kbps?: number | null;
  /** A frame shape for this export only; the project keeps its own. */
  frame?: FrameShape | null;
  made_for?: string | null;
}

export interface ExportOptions {
  store: {
    last_format: Format | null;
    per_format: Record<string, ExportSettings>;
    presets: { name: string; settings: ExportSettings }[];
  };
  available: { video: Record<string, { best: boolean; fast: boolean }>; gifski: boolean };
  recording_fps: number;
  reference: { w: number; h: number };
  ratio: [number, number];
  default_dir: string | null;
  places: Place[];
  newer?: string | null;
}

export interface ExportEstimate {
  canvas: { w: number; h: number };
  fps: number;
  frames: number;
  duration_ns: number;
  file: string;
  bytes_low: number;
  bytes_high: number;
  seconds: number;
  audio: boolean;
  less_compatible: string | null;
  too_large_for_fast: boolean;
  files?: string[];
  notes?: string[];
}

export const VIDEO_FPS = [15, 24, 25, 30, 50, 60];
export const GIF_FPS = [5, 8, 10, 12, 15, 20, 25, 30, 50];

export const FORMAT_ALLOWED: Record<Format, { video: VideoCodec[]; audio: AudioCodec[] }> = {
  mp4: { video: ['h264', 'hevc', 'av1'], audio: ['aac', 'opus', 'flac', 'alac', 'none'] },
  webm: { video: ['vp9', 'av1', 'vp8'], audio: ['opus', 'vorbis', 'none'] },
  gif: { video: ['gif'], audio: ['none'] },
  mov: { video: ['prores', 'h264', 'hevc'], audio: ['pcm', 'aac', 'none'] },
  webp: { video: ['webp'], audio: ['none'] },
};

/** GIF and animated WebP: no sound, image frame rates, a loop setting. */
export function isAnimation(f: Format): boolean {
  return f === 'gif' || f === 'webp';
}

export const VIDEO_LABELS: Record<VideoCodec, string> = {
  h264: 'H.264',
  hevc: 'HEVC (H.265)',
  av1: 'AV1',
  vp9: 'VP9',
  vp8: 'VP8 (legacy)',
  prores: 'ProRes 422',
  gif: 'GIF',
  webp: 'WebP',
};

export const AUDIO_LABELS: Record<AudioCodec, string> = {
  aac: 'AAC',
  opus: 'Opus',
  flac: 'FLAC (lossless)',
  alac: 'Apple Lossless',
  vorbis: 'Vorbis',
  pcm: 'PCM (uncompressed)',
  none: 'No audio',
};

export function forFormat(format: Format): ExportSettings {
  const base = {
    encoder: 'best' as const,
    quality: { tier: 'balanced' as const },
    upscale: false,
    gif: { mode: 'gifski' as const, quality: 80, motion_quality: 80, lossy: 100, colors: 256, dither: true, repeat: { kind: 'forever' as const } },
    out_dir: null,
    name: '{title}',
    audio_kbps: null,
    separate: false,
  };
  switch (format) {
    case 'mp4':
      return { ...base, format, video: 'h264', audio: 'aac', fps: 30, size: { kind: 'original' } };
    case 'webm':
      return { ...base, format, video: 'vp9', audio: 'opus', fps: 30, size: { kind: 'original' } };
    case 'gif':
      return { ...base, format, video: 'gif', audio: 'none', fps: 15, size: { kind: 'long', value: 960 } };
    case 'mov':
      return { ...base, format, video: 'prores', audio: 'pcm', fps: 30, size: { kind: 'original' } };
    case 'webp':
      return { ...base, format, video: format, audio: 'none', fps: 15, size: { kind: 'long', value: 960 } };
  }
}

export type FrameShape = 'original' | '16:9' | '4:3' | '1:1' | '4:5' | '9:16';

export interface Place {
  id: string;
  name: string;
  hint: string;
  settings: ExportSettings;
}

/** The settings of `place`, keeping what is about the file and not about the place. Copied as
 * JSON because `structuredClone` refuses Svelte's state objects. */
export function forPlace(place: Place, now: ExportSettings): ExportSettings {
  return { ...(JSON.parse(JSON.stringify(place.settings)) as ExportSettings), out_dir: now.out_dir, name: now.name, cover_file: now.cover_file };
}

/** The Size menu as [key, label]. A long side the menu would not list (the vertical
 * destination's 1920 outside GIF) gets its own entry, so the menu never shows blank. */
export function sizeOptions(isAnim: boolean, reference: { w: number; h: number } | null, current: SizeChoice): [string, string][] {
  const list: [string, string][] = [['original', reference ? `Original (${reference.w} × ${reference.h})` : 'Original']];
  if (isAnim) list.push(['long:960', 'Long side 960 (default)']);
  for (const c of isAnim ? [1080, 720, 480, 360, 240] : [2160, 1440, 1080, 720, 480]) list.push([`class:${c}`, `${c}p`]);
  if (current.kind === 'long' && !list.some(([k]) => k === `long:${current.value}`)) list.push([`long:${current.value}`, `Long side ${current.value}`]);
  list.push(['custom', 'Custom…']);
  return list;
}
