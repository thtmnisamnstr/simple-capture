export const EDITOR_COMMANDS = [
  'play_pause',
  'shuttle_back',
  'shuttle_stop',
  'shuttle_forward',
  'frame_back',
  'frame_forward',
  'second_back',
  'second_forward',
  'previous_cut',
  'next_cut',
  'previous_marker',
  'next_marker',
  'start',
  'end',
  'split',
  'hold',
  'delete',
  'mark_in',
  'mark_out',
  'clear',
  'add_text',
  'add_blur',
  'add_zoom',
  'draw',
  'add_marker',
  'add_picture',
  'add_video',
  'add_sticker',
  'add_music',
  'add_effect',
  'add_speech',
  'join_recording',
  'zoom_in',
  'zoom_out',
  'snapping',
  'save_frame',
  'export',
] as const;

export type EditorCommand = (typeof EDITOR_COMMANDS)[number];

type KeyLike = Pick<KeyboardEvent, 'key' | 'shiftKey' | 'metaKey' | 'ctrlKey'>;

const PLAIN: Record<string, EditorCommand> = {
  ' ': 'play_pause',
  j: 'shuttle_back',
  k: 'shuttle_stop',
  l: 'shuttle_forward',
  arrowup: 'previous_cut',
  arrowdown: 'next_cut',
  ';': 'previous_marker',
  "'": 'next_marker',
  home: 'start',
  end: 'end',
  s: 'split',
  h: 'hold',
  f: 'save_frame',
  delete: 'delete',
  backspace: 'delete',
  i: 'mark_in',
  o: 'mark_out',
  escape: 'clear',
  t: 'add_text',
  b: 'add_blur',
  z: 'add_zoom',
  d: 'draw',
  m: 'add_marker',
  p: 'add_picture',
  v: 'add_video',
  e: 'add_sticker',
  x: 'add_effect',
  r: 'add_speech',
  n: 'snapping',
};

export function keyCommand(e: KeyLike): EditorCommand | null {
  const k = e.key.toLowerCase();
  if (e.metaKey || e.ctrlKey) {
    if (k === 'e') return 'export';
    if (k === '=' || k === '+') return 'zoom_in';
    if (k === '-') return 'zoom_out';
    return null;
  }
  if (k === 'arrowleft') return e.shiftKey ? 'second_back' : 'frame_back';
  if (k === 'arrowright') return e.shiftKey ? 'second_forward' : 'frame_forward';
  return PLAIN[k] ?? null;
}

export function menuCommand(payload: unknown): EditorCommand | null {
  const c = (payload as { command?: unknown } | null)?.command;
  return typeof c === 'string' && (EDITOR_COMMANDS as readonly string[]).includes(c) ? (c as EditorCommand) : null;
}
