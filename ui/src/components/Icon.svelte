<script lang="ts" module>
  export type IconName =
    | 'display'
    | 'window'
    | 'app'
    | 'region'
    | 'pointer'
    | 'picker'
    | 'camera'
    | 'mic'
    | 'speaker'
    | 'switch'
    | 'close'
    | 'warning'
    | 'check'
    | 'folder'
    | 'export'
    | 'lock'
    | 'clock'
    | 'film'
    | 'chevron'
    | 'undo'
    | 'redo'
    | 'play'
    | 'pause'
    | 'start'
    | 'scissors'
    | 'trash'
    | 'link'
    | 'unlink'
    | 'phone'
    | 'devices'
    | 'cloud'
    | 'text'
    | 'notes'
    | 'blur'
    | 'zoom'
    | 'arrow'
    | 'box'
    | 'picture'
    | 'highlight'
    | 'smile'
    | 'music'
    | 'sparkle';

  const PATHS: Record<IconName, string> = {
    display: 'M2.5 3.5h11a1 1 0 0 1 1 1v6.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1ZM6 14.5h4M8 12v2.5',
    window: 'M2.5 3h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM1.5 5.8h13',
    app: 'M3 2.5h4v4H3zM9 2.5h4v4H9zM3 9.5h4v4H3zM9 9.5h4v4H9z',
    region: 'M2 5V3a1 1 0 0 1 1-1h2M11 2h2a1 1 0 0 1 1 1v2M14 11v2a1 1 0 0 1-1 1h-2M5 14H3a1 1 0 0 1-1-1v-2',
    pointer: 'M4 2.5 12.5 9 8.6 9.6 10.7 13.8 9 14.6 6.9 10.4 4 13Z',
    picker: 'M2.5 4.5h7a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1ZM5.5 2.5h8a1 1 0 0 1 1 1v6',
    camera: 'M2.5 4.5h7a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1ZM10.5 7l4-2.2v6.4l-4-2.2',
    phone: 'M5.5 1.5h5a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1ZM7 12.5h2',
    devices: 'M3 3h6a1 1 0 0 1 1 1v6H2V4a1 1 0 0 1 1-1ZM.8 12.2h9.6M12 5.5h2.2a.8.8 0 0 1 .8.8v7.4a.8.8 0 0 1-.8.8H12a.8.8 0 0 1-.8-.8V6.3a.8.8 0 0 1 .8-.8Z',
    cloud: 'M4.6 12.5h7a2.9 2.9 0 0 0 .5-5.76A4.2 4.2 0 0 0 4 6.2a3.2 3.2 0 0 0 .6 6.3Z',
    text: 'M1.5 13 5.5 3l4 10M3 9.5h5M14 8.5V13M14 10.8a1.9 1.9 0 1 1-3.8 0 1.9 1.9 0 0 1 3.8 0Z',
    notes: 'M3.5 2.5h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1ZM5 5.8h6M5 8h6M5 10.2h3.5',
    blur: 'M3.5 2.5h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1ZM2.5 6.2h11M2.5 9.8h11M6.2 2.5v11M9.8 2.5v11',
    zoom: 'M7 2.2a4.8 4.8 0 1 1 0 9.6 4.8 4.8 0 0 1 0-9.6ZM10.5 10.5l3.6 3.6M7 4.8v4.4M4.8 7h4.4',
    smile: 'M8 2.2a5.8 5.8 0 1 1 0 11.6A5.8 5.8 0 0 1 8 2.2ZM5.4 9.4a3 3 0 0 0 5.2 0M6 6.3h.01M10 6.3h.01',
    music: 'M6 12V3.6l7-1.4v8.2M6 12a1.8 1.8 0 1 1-1.8-1.8A1.8 1.8 0 0 1 6 12ZM13 10.4a1.8 1.8 0 1 1-1.8-1.8 1.8 1.8 0 0 1 1.8 1.8Z',
    sparkle: 'M7 2.5 8.4 6.6 12.5 8 8.4 9.4 7 13.5 5.6 9.4 1.5 8 5.6 6.6ZM12.8 2v3M14.3 3.5h-3',
    arrow: 'M3 13 12.5 3.5M6.5 3.2h6.3v6.3',
    clock: 'M8 2.2a5.8 5.8 0 1 1-5.4 3.7M2.4 2.6v3.4h3.4M8 4.9V8l2.2 1.5',
    picture: 'M3 3h10a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM2.2 11.5l3.3-3.3 2.6 2.6 2-2 3.6 3.4M10.2 6.2h.01',
    box: 'M3 3.5h10a.8.8 0 0 1 .8.8v7.4a.8.8 0 0 1-.8.8H3a.8.8 0 0 1-.8-.8V4.3a.8.8 0 0 1 .8-.8Z',
    highlight: 'M9.8 2.5l3.7 3.7-6 6H3.8V8.5zM2.5 14.5h11',
    link: 'M6.6 9.4l2.8-2.8M7.4 4.6l1.1-1.1a2.6 2.6 0 0 1 3.7 3.7l-1.1 1.1M8.6 11.4l-1.1 1.1a2.6 2.6 0 0 1-3.7-3.7l1.1-1.1',
    unlink: 'M7.4 4.6l1.1-1.1a2.6 2.6 0 0 1 3.7 3.7l-1.1 1.1M8.6 11.4l-1.1 1.1a2.6 2.6 0 0 1-3.7-3.7l1.1-1.1M2.5 2.5l2 2M13.5 13.5l-2-2',
    mic: 'M8 1.8a2 2 0 0 1 2 2v3.7a2 2 0 0 1-4 0V3.8a2 2 0 0 1 2-2ZM4.3 7.2a3.7 3.7 0 0 0 7.4 0M8 11v3',
    speaker: 'M2.5 6h2.3L8 3.2v9.6L4.8 10H2.5zM10.6 5.6a3.2 3.2 0 0 1 0 4.8M12.3 3.8a5.6 5.6 0 0 1 0 8.4',
    switch: 'M3 6.5a5 5 0 0 1 9-2.2M13 9.5a5 5 0 0 1-9 2.2M12.3 1.8v2.8H9.5M3.7 14.2v-2.8h2.8',
    close: 'm4.5 4.5 7 7m0-7-7 7',
    warning: 'M8 2.2 14.3 13.3H1.7ZM8 6.4v3.3M8 11.6v.2',
    check: 'm3.5 8.3 3 3 6-6.6',
    folder: 'M1.8 4a1 1 0 0 1 1-1h3.4l1.5 1.6h5.5a1 1 0 0 1 1 1v6.9a1 1 0 0 1-1 1H2.8a1 1 0 0 1-1-1Z',
    export: 'M8 1.8v8.4M5.2 4.4 8 1.6l2.8 2.8M4.8 6.8H3.6a1 1 0 0 0-1 1v5.6a1 1 0 0 0 1 1h8.8a1 1 0 0 0 1-1V7.8a1 1 0 0 0-1-1h-1.2',
    lock: 'M4 7.2h8a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1ZM5.4 7.2V5a2.6 2.6 0 0 1 5.2 0v2.2',
    film: 'M2.5 2.5h11v11h-11zM5 2.5v11M11 2.5v11M2.5 6h2.5M2.5 10h2.5M11 6h2.5M11 10h2.5',
    chevron: 'm6 3.5 4.5 4.5L6 12.5',
    undo: 'M5.5 3.5 2.5 6.5l3 3M2.8 6.5h6.7a3.8 3.8 0 0 1 0 7.6H7',
    redo: 'm10.5 3.5 3 3-3 3M13.2 6.5H6.5a3.8 3.8 0 0 0 0 7.6H9',
    play: 'M5 3.2v9.6L12.8 8Z',
    pause: 'M4.5 3h2.6v10H4.5zM8.9 3h2.6v10H8.9z',
    start: 'M4 3.5v9M12.5 3.8 6.5 8l6 4.2Z',
    scissors: 'M5.4 5a1.9 1.9 0 1 1-3.8 0 1.9 1.9 0 0 1 3.8 0ZM5.4 11a1.9 1.9 0 1 1-3.8 0 1.9 1.9 0 0 1 3.8 0ZM5 6.2l9 6M5 9.8l9-6',
    trash: 'M2.8 4.5h10.4M6.4 4.5V2.8h3.2v1.7M4.4 4.5l.6 8.6a1 1 0 0 0 1 .9h4a1 1 0 0 0 1-.9l.6-8.6',
  };

  const FILLED: Partial<Record<IconName, true>> = { play: true, pause: true };
</script>

<script lang="ts">
  let { name, size = 16, title }: { name: IconName; size?: number; title?: string } = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 16 16"
  role={title ? 'img' : undefined}
  aria-hidden={title ? undefined : 'true'}
  aria-label={title}
>
  <path
    d={PATHS[name]}
    fill={FILLED[name] ? 'currentColor' : 'none'}
    stroke="currentColor"
    stroke-width={FILLED[name] ? 0 : 1.35}
    stroke-linecap="round"
    stroke-linejoin="round"
  />
</svg>

<style>
  .icon {
    flex: none;
    display: block;
  }
</style>
