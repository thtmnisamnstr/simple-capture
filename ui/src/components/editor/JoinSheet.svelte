<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import { appApi, whenLabel, type LibraryItem } from '../../lib/appinfo.ts';
  import { editor, formatTime, type JoinPart } from '../../lib/editor.ts';
  import Modal from '../Modal.svelte';

  let {
    open,
    playhead,
    duration,
    onclose,
  }: {
    /** The project that is open: it can't be joined to itself. */
    open: string;
    playhead: number;
    duration: number;
    onclose: () => void;
  } = $props();

  type Where = 'start' | 'playhead' | 'end';
  let items = $state<LibraryItem[] | null>(null);
  let chosen = $state<string | null>(null);
  let part = $state<JoinPart>('all');
  let where = $state<Where>('end');
  let busy = $state(false);
  let error = $state<string | null>(null);

  const item = $derived(items?.find((i) => i.dir === chosen) ?? null);
  const PARTS: [JoinPart, string][] = [
    ['all', 'Everything'],
    ['screen', 'Only the Screen'],
    ['camera', 'Only the Camera'],
    ['sound', 'Only the Sound'],
  ];
  const PLACES: [Where, string][] = [
    ['start', 'At the Beginning'],
    ['playhead', 'At the Playhead'],
    ['end', 'At the End'],
  ];
  const HINTS: Record<JoinPart, string> = {
    all: 'Its screen, camera and sound go in with your edits, and this video gets longer.',
    screen: 'Its screen goes in without its camera and sound, and this video gets longer.',
    camera: 'Its camera and microphone go over this video, which keeps its length.',
    sound: 'Its sound goes over this video, which keeps its length.',
  };

  const has = (p: JoinPart) => !item || (p === 'camera' ? item.has_camera || !!item.camera_main : p === 'sound' ? item.has_sound !== false : true);
  /** It lies over what is there, so it can't start where the video ends. */
  const over = $derived(part === 'camera' || part === 'sound');
  const late = $derived(over && duration - playhead < 1e9);
  const at = $derived(where === 'start' ? 0 : where === 'end' ? duration : playhead);

  $effect(() => {
    if (!has(part)) part = 'all';
    if (over && where === 'end') where = 'playhead';
    if (late && where === 'playhead') where = 'start';
  });

  $effect(() => {
    appApi
      .library()
      .then((l) => (items = l.items.filter((i) => i.dir !== open && !i.unreadable && i.state !== 'recording' && (i.duration_ns ?? 0) > 0)))
      .catch((e) => (error = errorText(e)));
  });

  async function join() {
    if (!item || busy) return;
    busy = true;
    error = null;
    try {
      await editor.addRecording(item.dir, part, at);
      onclose();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal kind="sheet" label="Join a Recording" width={480} onclose={() => !busy && onclose()}>
  <h1>Join a Recording</h1>
  <div class="list" role="listbox" aria-label="Recordings">
    {#each items ?? [] as i (i.dir)}
      <button class="item" role="option" aria-selected={chosen === i.dir} disabled={busy} onclick={() => (chosen = i.dir)} ondblclick={join}>
        <span class="title">{i.title}</span>
        <span class="caption muted tnum">{whenLabel(i.created_at)} · {formatTime(i.duration_ns ?? 0)}{i.has_camera ? ' · camera' : ''}</span>
      </button>
    {:else}
      <p class="empty">{items ? 'There is no other recording in your Library.' : error ? '' : 'Loading…'}</p>
    {/each}
  </div>
  <div class="group">
    <div class="grow">
      <label class="glabel" for="join-part">Add</label>
      <span class="gcontrol">
        <select id="join-part" bind:value={part} disabled={busy}>
          {#each PARTS as [p, label] (p)}<option value={p} disabled={!has(p)}>{label}</option>{/each}
        </select>
      </span>
    </div>
    <div class="grow">
      <label class="glabel" for="join-where">Where</label>
      <span class="gcontrol">
        <select id="join-where" bind:value={where} disabled={busy}>
          {#each PLACES as [w, label] (w)}<option value={w} disabled={(w === 'end' && over) || (w === 'playhead' && late)}>{label}{w === 'playhead' ? ` (${formatTime(playhead)})` : ''}</option>{/each}
        </select>
      </span>
    </div>
  </div>
  <p class="caption muted hint">{HINTS[part]} The other recording stays as it is.</p>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
  <footer>
    <button onclick={onclose} disabled={busy}>Cancel</button>
    <button class="primary" onclick={join} disabled={!item || busy}>{busy ? 'Joining…' : 'Join'}</button>
  </footer>
</Modal>

<style>
  h1 {
    margin: 14px 16px 8px;
  }
  .list {
    margin: 0 16px 10px;
    min-height: 120px;
    max-height: 240px;
    overflow-y: auto;
    border-radius: 8px;
    background: var(--fill);
    padding: 4px;
  }
  .item {
    display: flex;
    width: 100%;
    justify-content: space-between;
    gap: 12px;
    padding: 6px 8px;
    border-radius: 6px;
    box-shadow: none;
    background: transparent;
  }
  .item[aria-selected='true'] {
    background: var(--accent);
    color: #fff;
  }
  .item[aria-selected='true'] .muted {
    color: inherit;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item .caption {
    flex: none;
  }
  .empty {
    color: var(--label-2);
    padding: 8px;
  }
  .group {
    margin: 0 16px;
  }
  .hint {
    margin: 8px 20px 0;
  }
  .err {
    margin: 8px 20px 0;
    color: var(--red);
  }
  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 14px 16px;
  }
</style>
