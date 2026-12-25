<script lang="ts">
  import { api, errorText } from '../lib/api.ts';
  import {
    ADD_FROM_FOLDER,
    CLOUD,
    COPY_TO_CLOUD,
    COPY_WITH_PHONE,
    cloudApi,
    IMPORT_VIDEO,
    droppable,
    importFailedText,
    importProgressText,
    type VideoImport,
    SEND_TO_PHONE,
    SHARE,
    openedText,
    shareAt,
    addFromFolder,
    appApi,
    clickSelect,
    folderName,
    isEditable,
    itemLength,
    linkApi,
    LIBRARY_SORTS,
    PAIR_ASK_BODY,
    pairAskTitle,
    posterUrl,
    sortItems,
    whenLabel,
    type Library as LibraryData,
    type LibraryItem,
    type LibrarySort,
  } from '../lib/appinfo.ts';
  import { editor } from '../lib/editor.ts';
  import { onEvent } from '../lib/events.ts';
  import { formatBytes, formatElapsed, hostOs, revealLabel } from '../lib/format.ts';
  import { isObject } from '../lib/guards.ts';
  import Icon from '../components/Icon.svelte';
  import CloudSheet from '../components/library/CloudSheet.svelte';
  import LinkSheet from '../components/library/LinkSheet.svelte';

  const SORT_KEY = 'sc.library-sort';

  let lib = $state<LibraryData | null>(null);
  let error: string | null = $state(null);
  let loadError: string | null = $state(null);
  let query = $state('');
  let selected = $state<string[]>([]);
  let anchor: string | null = null;
  let confirming = $state<LibraryItem[] | null>(null);
  let recoveryOf = $state<LibraryItem | null>(null);
  const TRACK_NAMES: Record<string, string> = { mic: 'Microphone', camera: 'Camera', system_audio: 'System audio', device_audio: 'Device sound' };
  const trackName = (id = '') => TRACK_NAMES[id] ?? (id.startsWith('screen') ? 'Screen' : id || 'A track');
  let busy = $state(false);
  let sort = $state<LibrarySort>(loadSort());
  let renaming: string | null = $state(null);
  let draft = $state('');
  let renameTimer: ReturnType<typeof setTimeout> | undefined;
  const mac = hostOs() === 'macos';
  let linkSheet = $state<{ send: LibraryItem | null; notice?: string | null } | null>(null);
  let cloudSheet = $state<{ put: LibraryItem | null } | null>(null);
  /** This copy of the app can use iCloud (ADR-101). */
  let hasCloud = $state(false);
  /** The video import running now (ADR-092). */
  let importing = $state<{ name?: string; fraction: number; waiting: number } | null>(null);
  /** Files are being dragged over the window. */
  let dropping = $state(false);
  /** An opened `.scpair` file waiting for Pair or Cancel (ADR-082). */
  let pairAsk = $state<{ name: string; code: string } | null>(null);

  async function pairFromFile(code: string) {
    pairAsk = null;
    linkSheet = { send: null };
    try {
      await linkApi.pairEnter(code);
    } catch (e) {
      linkSheet = { send: null, notice: errorText(e) };
    }
  }

  function open(i: LibraryItem) {
    clearTimeout(renameTimer);
    if (editable(i) && !renaming) run(() => editor.open(i.dir));
  }

  const items = $derived(
    sortItems(
      (lib?.items ?? []).filter((i) => !query.trim() || i.title.toLowerCase().includes(query.trim().toLowerCase())),
      sort,
    ),
  );
  const total = $derived((lib?.items ?? []).reduce((n, i) => n + i.bytes, 0));
  const chosen = $derived(items.filter((i) => selected.includes(i.dir)));
  const current = $derived(chosen.length === 1 ? chosen[0] : null);

  function loadSort(): LibrarySort {
    try {
      const v = localStorage.getItem(SORT_KEY);
      return LIBRARY_SORTS.some((s) => s.value === v) ? (v as LibrarySort) : 'newest';
    } catch {
      return 'newest';
    }
  }

  $effect(() => {
    try {
      localStorage.setItem(SORT_KEY, sort);
    } catch {
      /* private mode */
    }
  });

  async function load() {
    try {
      lib = await appApi.library();
      const dirs = new Set(lib.items.map((i) => i.dir));
      selected = selected.filter((d) => dirs.has(d));
      loadError = null;
    } catch (e) {
      loadError = errorText(e);
    }
  }

  $effect(() => {
    load();
    cloudApi.status().then(
      (s) => (hasCloud = s.available),
      () => {},
    );
    const onFocus = () => load();
    window.addEventListener('focus', onFocus);
    const offs = [
      onEvent('library-changed', isObject, () => load()),
      onEvent('recording-state', isObject, () => load()),
      onEvent('link-show', isObject, (v) => {
        linkSheet = { send: null, notice: typeof v.error === 'string' ? v.error : null };
      }),
      onEvent('link-pair-ask', isObject, (v) => {
        if (typeof v.code === 'string') pairAsk = { name: typeof v.name === 'string' && v.name ? v.name : 'the other device', code: v.code };
      }),
      onEvent('library-opened', isObject, (v) => {
        const said = openedText(v as { dir?: string; error?: string; path?: string });
        if (said) error = said;
        else if (typeof v.dir === 'string') {
          selected = [v.dir];
          anchor = v.dir;
        }
      }),
      onEvent('video-import', isObject, (v) => onImport(v as unknown as VideoImport)),
      onEvent('tauri://drag-enter', isObject, (v) => {
        const paths = Array.isArray(v.paths) ? (v.paths as unknown[]).map(String) : [];
        dropping = mac && paths.some(droppable);
      }),
      onEvent('tauri://drag-leave', (v): v is unknown => true, () => (dropping = false)),
      onEvent('tauri://drag-drop', (v): v is unknown => true, () => (dropping = false)),
      onEvent('project-renamed', isObject, (r) => {
        if (typeof r.from === 'string' && typeof r.to === 'string') selected = selected.map((d) => (d === r.from ? (r.to as string) : d));
      }),
    ];
    return () => {
      window.removeEventListener('focus', onFocus);
      offs.forEach((off) => off());
    };
  });

  async function run(f: () => Promise<unknown>) {
    error = null;
    busy = true;
    try {
      await f();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  const editable = isEditable;
  const trashable = (i: LibraryItem) => !!i.unreadable || i.state !== 'recording';

  function pick(e: MouseEvent, i: LibraryItem) {
    if (renaming) return;
    const r = clickSelect(
      items.map((x) => x.dir),
      selected,
      anchor,
      i.dir,
      { toggle: e.metaKey || e.ctrlKey, extend: e.shiftKey },
    );
    selected = r.selected;
    anchor = r.anchor;
  }

  function startRename(i: LibraryItem) {
    if (!editable(i)) return;
    selected = [i.dir];
    renaming = i.dir;
    draft = i.title;
  }

  function commitRename() {
    const dir = renaming;
    const item = items.find((i) => i.dir === dir);
    renaming = null;
    if (!dir || !item) return;
    const title = draft.trim();
    if (!title || title === item.title) return;
    run(async () => {
      const r = await appApi.rename(folderName(dir), title);
      selected = [r.dir];
      anchor = r.dir;
      await load();
    });
  }

  function trashAll(list: LibraryItem[]) {
    confirming = null;
    selected = [];
    run(async () => {
      for (const c of list) await appApi.trash(folderName(c.dir));
      await load();
    });
  }

  function addFolder() {
    run(async () => {
      const dir = await addFromFolder();
      await load();
      if (dir) {
        selected = [dir];
        anchor = dir;
      }
    });
  }

  function onImport(v: VideoImport) {
    if (v.state === 'preparing') {
      importing = { name: v.name, fraction: v.fraction ?? 0, waiting: v.waiting ?? 0 };
    } else if (v.state === 'queued') {
      if (importing) importing = { ...importing, waiting: v.waiting ?? importing.waiting };
    } else if (v.state === 'failed') {
      error = importFailedText(v);
    } else if (v.state === 'cancelled' || v.state === 'idle') {
      importing = null;
    }
  }

  function importVideo() {
    run(() => appApi.importVideo());
  }

  function focusSelect(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  function onKey(e: KeyboardEvent) {
    if (pairAsk) {
      if (e.key === 'Escape') pairAsk = null;
      return;
    }
    if (linkSheet) {
      if (e.key === 'Escape') linkSheet = null;
      return;
    }
    if (cloudSheet) {
      if (e.key === 'Escape') cloudSheet = null;
      return;
    }
    if (confirming || renaming || (e.target as HTMLElement)?.tagName === 'INPUT') return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      selected = items.map((i) => i.dir);
      return;
    }
    if (e.key === 'Escape') selected = [];
    if (!chosen.length) return;
    if ((e.key === 'Backspace' || e.key === 'Delete') && (e.metaKey || e.ctrlKey)) {
      const list = chosen.filter(trashable);
      if (list.length) confirming = list;
    }
    if (!current) return;
    const onControl = !!(e.target as HTMLElement | null)?.closest('button, select, [role="dialog"]');
    if (e.key === 'Enter' && !onControl && editable(current)) run(() => editor.open(current!.dir));
    if (e.key === 'F2') startRename(current);
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="window library">
  <header class="toolbar" data-tauri-drag-region>
    <h1 data-tauri-drag-region>Library</h1>
    <span class="caption tnum" data-tauri-drag-region>
      {lib ? `${lib.items.length} recording${lib.items.length === 1 ? '' : 's'} · ${formatBytes(total)}` : ''}
      {lib?.free_bytes != null ? ` · ${formatBytes(lib.free_bytes)} free` : ''}
    </span>
    <span class="spacer" data-tauri-drag-region></span>
    <select class="sort" aria-label="Sort recordings" bind:value={sort}>
      {#each LIBRARY_SORTS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
    </select>
    <input class="search" type="search" placeholder="Search" aria-label="Search recordings" bind:value={query} />
    <button onclick={() => lib && api.reveal(lib.root)} title={revealLabel()}><Icon name="folder" size={14} />Open Folder</button>
  </header>

  {#if error ?? loadError}<p class="warn" role="alert"><Icon name="warning" size={14} /><span>{error ?? loadError}</span></p>{/if}

  {#if lib && !lib.items.length}
    <div class="empty">
      <span class="badge-icon"><Icon name="film" size={22} /></span>
      <p>No recordings yet.</p>
      <p class="caption">Recordings you make appear here.</p>
    </div>
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
    <ul class="grid" role="listbox" aria-label="Recordings" aria-multiselectable="true" onclick={(e) => e.target === e.currentTarget && (selected = [])}>
      {#each items as i (i.dir)}
        {@const on = selected.includes(i.dir)}
        <li
          role="option"
          aria-selected={on}
          aria-disabled={i.unreadable ? 'true' : undefined}
          class:selected={on}
          class:unreadable={!!i.unreadable}
          title={i.unreadable}
          tabindex="0"
          onclick={(e) => pick(e, i)}
          ondblclick={() => open(i)}
          onkeydown={(e) => e.key === ' ' && (selected = [i.dir])}
        >
          <div class="poster">
            {#if i.unreadable}
              <span class="cant"><Icon name="warning" size={22} /></span>
            {:else if i.state !== 'recording'}
              {#key `${i.state}-${i.duration_ns ?? 0}`}
                <img src="{posterUrl(i.dir)}?v={i.state}-{i.duration_ns ?? 0}" alt="" loading="lazy" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')} />
              {/key}
            {/if}
            {#if !i.unreadable}<span class="len tnum">{formatElapsed(itemLength(i))}</span>{/if}
            {#if i.unreadable}<span class="state bad">Can’t Open</span>
            {:else if i.state === 'recording'}<span class="state live">Recording</span>
            {:else if i.state === 'recovered'}<span class="state">Recovered</span>
            {:else if i.state === 'damaged'}<span class="state damaged">Damaged</span>{/if}
          </div>
          <div class="meta">
            {#if renaming === i.dir}
              <input
                class="rename"
                aria-label="Name"
                maxlength="100"
                bind:value={draft}
                use:focusSelect
                onclick={(e) => e.stopPropagation()}
                ondblclick={(e) => e.stopPropagation()}
                onkeydown={(e) => {
                  e.stopPropagation();
                  if (e.key === 'Enter') commitRename();
                  if (e.key === 'Escape') renaming = null;
                }}
                onblur={commitRename}
              />
            {:else}
              <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
              <span
                class="name"
                title={folderName(i.dir)}
                onclick={(e) => {
                  if (on && selected.length === 1 && !e.metaKey && !e.shiftKey) {
                    e.stopPropagation();
                    clearTimeout(renameTimer);
                    renameTimer = setTimeout(() => startRename(i), 500);
                  }
                }}>{i.title}</span
              >
            {/if}
            {#if i.unreadable}
              <span class="caption">{i.unreadable}</span>
            {:else}
              <span class="caption tnum">{whenLabel(i.created_at)} · {formatBytes(i.bytes)}{i.has_camera ? ' · camera' : ''}</span>
            {/if}
          </div>
        </li>
      {:else}
        <p class="caption muted">No recording matches “{query}”.</p>
      {/each}
    </ul>
  {/if}

  {#if importing}
    <div class="importing" role="status">
      <span class="caption tnum">{importProgressText(importing)}</span>
      <progress max="1" value={importing.fraction} aria-label="Import progress"></progress>
      <button onclick={() => void appApi.cancelImportVideo()} aria-label="Cancel the import">Cancel</button>
    </div>
  {/if}
  {#if dropping}
    <div class="dropzone" aria-hidden="true"><span>Drop to add to the Library: videos become new projects.</span></div>
  {/if}

  <footer>
    {#if !chosen.length}
      <button class="add" disabled={busy} onclick={addFolder}>{ADD_FROM_FOLDER}</button>
      {#if mac}<button class="add" disabled={busy} onclick={importVideo}><Icon name="film" size={14} />{IMPORT_VIDEO}</button>{/if}
      {#if mac}<button class="add" onclick={() => (linkSheet = { send: null })}><Icon name="devices" size={14} />{COPY_WITH_PHONE}</button>{/if}
      {#if hasCloud}<button class="add" onclick={() => (cloudSheet = { put: null })}><Icon name="cloud" size={14} />{CLOUD}</button>{/if}
    {/if}
    {#if current?.unreadable}
      <span class="caption sel">{current.title}</span>
      <button disabled={busy} onclick={() => (confirming = [current!])}><Icon name="trash" size={14} />Move to Trash</button>
      <button onclick={() => api.reveal(current!.dir)}>{revealLabel()}</button>
    {:else if current}
      <span class="caption sel">{current.title}</span>
      <button disabled={busy || !editable(current)} onclick={() => (confirming = [current!])}><Icon name="trash" size={14} />Move to Trash</button>
      <button disabled={busy || !editable(current)} onclick={() => startRename(current!)}>Rename</button>
      <button disabled={busy || !editable(current)} onclick={() => run(() => appApi.duplicate(folderName(current!.dir)).then((r) => (selected = [r.dir])))}>Duplicate</button>
      {#if current.state === 'recovered' || current.state === 'damaged'}
        <button onclick={() => (recoveryOf = current)}>What Was Recovered…</button>
      {/if}
      <button onclick={() => api.reveal(current!.dir)}>{revealLabel()}</button>
      {#if mac}<button disabled={busy || !editable(current)} onclick={(e) => run(() => appApi.shareProject(folderName(current!.dir), 'library', shareAt(e)))}>{SHARE}</button>{/if}
      {#if mac}<button disabled={busy || !editable(current)} onclick={() => (linkSheet = { send: current })}>{SEND_TO_PHONE}</button>{/if}
      {#if hasCloud}<button disabled={busy || !editable(current)} onclick={() => (cloudSheet = { put: current })}>{COPY_TO_CLOUD}</button>{/if}
      <button disabled={busy || !editable(current)} onclick={() => run(() => appApi.exportFrom(folderName(current!.dir)))}><Icon name="export" size={14} />Export…</button>
      <button class="primary" disabled={busy || !editable(current)} onclick={() => run(() => editor.open(current!.dir))}>Edit</button>
    {:else if chosen.length > 1}
      <span class="caption sel tnum">{chosen.length} recordings · {formatBytes(chosen.reduce((n, i) => n + i.bytes, 0))}</span>
      <button disabled={busy || !chosen.some(trashable)} onclick={() => (confirming = chosen.filter(trashable))}><Icon name="trash" size={14} />Move {chosen.filter(trashable).length} to Trash</button>
    {:else}
      <span class="caption muted sel">Select a recording. Double-click to edit it; click its name to rename it.</span>
    {/if}
  </footer>

  {#if linkSheet}
    <LinkSheet send={linkSheet.send} notice={linkSheet.notice} onclose={() => ((linkSheet = null), load())} />
  {/if}

  {#if cloudSheet}
    <CloudSheet put={cloudSheet.put} onclose={() => ((cloudSheet = null), load())} />
  {/if}

  {#if recoveryOf}
    {@const r = recoveryOf}
    <div class="scrim" role="presentation" onclick={() => (recoveryOf = null)}></div>
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rec-h">
      <h2 id="rec-h">{r.state === 'damaged' ? `“${r.title}” is damaged` : `“${r.title}” was recovered`}</h2>
      <p class="caption">
        {r.state === 'damaged'
          ? 'simple-capture stopped unexpectedly during this recording, and some of it could not be read. What could be read is kept, and you can still edit and export it.'
          : 'simple-capture stopped unexpectedly during this recording. It was rebuilt from what was saved; at most the last second or so is missing.'}
      </p>
      {#if r.recovery?.dropped?.length}
        <h3>Left out</h3>
        <ul class="plainlist">
          {#each r.recovery.dropped as d, i (i)}
            <li class="caption">{trackName(d.track_id)}{d.reason ? `: ${d.reason}` : ''}</li>
          {/each}
        </ul>
      {/if}
      {#if r.recovery?.notes?.length}
        <h3>Notes</h3>
        <ul class="plainlist">
          {#each r.recovery.notes as n, i (i)}<li class="caption">{n}</li>{/each}
        </ul>
      {/if}
      <div class="row">
        <button onclick={() => api.reveal(r.dir)}>{revealLabel()}</button>
        <button onclick={() => ((confirming = [r]), (recoveryOf = null))}><Icon name="trash" size={14} />Move to Trash</button>
        <button class="primary" disabled={!(r.duration_ns ?? 0)} onclick={() => run(() => editor.open(r.dir)).then(() => (recoveryOf = null))}>Edit</button>
      </div>
    </div>
  {/if}

  {#if pairAsk}
    {@const ask = pairAsk}
    <div class="scrim" role="presentation" onclick={() => (pairAsk = null)}></div>
    <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="pair-ask-h">
      <h2 id="pair-ask-h">{pairAskTitle(ask.name)}</h2>
      <p class="caption">{PAIR_ASK_BODY}</p>
      <div class="row">
        <button onclick={() => (pairAsk = null)}>Cancel</button>
        <button class="primary" onclick={() => pairFromFile(ask.code)}>Pair</button>
      </div>
    </div>
  {/if}

  {#if confirming && confirming.length}
    {@const list = confirming}
    <div class="scrim" role="presentation" onclick={() => (confirming = null)}></div>
    <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="trash-h">
      <h2 id="trash-h">{list.length === 1 ? `Move “${list[0].title}” to the Trash?` : `Move ${list.length} recordings to the Trash?`}</h2>
      <p class="caption">
        {list.length === 1 ? 'Its recording and edits go' : `Their recordings and edits (${formatBytes(list.reduce((n, i) => n + i.bytes, 0))}) go`} to the Trash, where you
        can still restore them. Exported videos are kept.
      </p>
      <div class="row">
        <button onclick={() => (confirming = null)}>Cancel</button>
        <button class="primary danger" onclick={() => trashAll(list)}>Move to Trash</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .library {
    display: flex;
    flex-direction: column;
    height: 100vh;
    box-sizing: border-box;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 30px 16px 10px;
    border-bottom: 1px solid var(--separator);
  }
  .toolbar h1 {
    margin: 0;
    font-size: 15px;
  }
  .spacer {
    flex: 1;
  }
  .search {
    width: 180px;
  }
  .sort {
    width: auto;
  }
  .rename {
    width: 100%;
    font-weight: 600;
    min-height: 20px;
    padding: 0 4px;
    box-sizing: border-box;
  }
  .grid {
    flex: 1;
    min-height: 0;
    overflow: auto;
    list-style: none;
    margin: 0;
    padding: 14px 16px;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 14px;
    align-content: start;
  }
  li {
    border-radius: 10px;
    padding: 6px;
    cursor: default;
    outline: none;
  }
  li:focus-visible,
  li.selected {
    background: var(--fill-2);
  }
  li.selected .poster {
    box-shadow: 0 0 0 2px var(--accent);
  }
  li.unreadable .poster,
  li.unreadable .meta {
    opacity: 0.5;
  }
  .cant {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--label-2);
  }
  .poster {
    position: relative;
    aspect-ratio: 16 / 10;
    border-radius: 7px;
    overflow: hidden;
    background: var(--fill-3, #0002);
  }
  .poster img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #000;
  }
  .len {
    position: absolute;
    right: 6px;
    bottom: 6px;
    padding: 1px 6px;
    border-radius: 5px;
    background: #000a;
    color: #fff;
    font-size: 11px;
  }
  .state {
    position: absolute;
    left: 6px;
    top: 6px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--orange);
    color: #fff;
    font-size: 10.5px;
    font-weight: 600;
  }
  .state.live,
  .state.damaged {
    background: var(--red, #d93025);
  }
  .state.bad {
    background: var(--label-2);
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 6px 2px 0;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 4px;
  }
  .empty p {
    margin: 0;
  }
  .badge-icon {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    color: #fff;
    background: var(--label-3);
    margin-bottom: 6px;
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    padding: 10px 16px 12px;
    border-top: 1px solid var(--separator);
  }
  .add {
    margin-right: 8px;
  }
  .importing {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 16px;
    border-top: 1px solid var(--separator);
  }
  .importing progress {
    flex: 1;
    min-width: 80px;
  }
  .dropzone {
    position: fixed;
    inset: 8px;
    display: grid;
    place-items: center;
    border: 2px dashed var(--accent);
    border-radius: 12px;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    pointer-events: none;
    font-weight: 600;
  }
  .sel {
    flex: 1 1 40px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .warn {
    margin: 8px 16px 0;
  }
  .scrim {
    position: fixed;
    inset: 0;
    background: #0004;
  }
  .dialog {
    position: fixed;
    left: 50%;
    top: 30%;
    transform: translate(-50%, -30%);
    width: min(380px, 90vw);
    padding: 16px;
    border-radius: 12px;
    background: var(--window-bg, var(--bg));
    box-shadow: 0 12px 40px #0006;
  }
  .dialog h2 {
    margin: 0 0 6px;
    font-size: 14px;
  }
  .dialog .row {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 12px;
  }
  .danger {
    background: var(--red, #d93025);
  }
  .plainlist {
    margin: 0 0 10px;
    padding-left: 18px;
    max-height: 160px;
    overflow: auto;
  }
  h3 {
    margin: 8px 0 4px;
    font-size: 12px;
  }
</style>
