<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import {
    CLOUD_ABOUT,
    CLOUD_KEPT,
    CLOUD_OFF,
    CLOUD_REMOVE_ASK,
    CLOUD_TITLE,
    COPY_HERE,
    cloudApi,
    cloudItemText,
    cloudOutcomeText,
    folderName,
    whenLabel,
    type CloudItem,
    type CloudStatus,
    type LibraryItem,
    otherCopyText,
  } from '../../lib/appinfo.ts';
  import { onEvent } from '../../lib/events.ts';
  import { formatBytes } from '../../lib/format.ts';
  import { isObject } from '../../lib/guards.ts';
  import Icon from '../Icon.svelte';

  /** `put`: a recording to copy as soon as iCloud is on. */
  let { put = null, onclose }: { put?: LibraryItem | null; onclose: () => void } = $props();

  let st = $state<CloudStatus | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let waiting: LibraryItem | null = null;

  const running = $derived(st?.running ?? null);
  const said = $derived(st?.last ? cloudOutcomeText(st.last) : null);
  const used = $derived((st?.items ?? []).reduce((n, i) => n + i.bytes, 0));

  let looking = false;
  async function look() {
    if (looking) return;
    looking = true;
    try {
      st = await cloudApi.status();
      if (st.on && st.ready && waiting) {
        const it = waiting;
        waiting = null;
        await cloudApi.put(folderName(it.dir));
        st = await cloudApi.status();
      }
    } catch (e) {
      error = errorText(e);
    } finally {
      looking = false;
    }
  }

  async function run(f: () => Promise<unknown>) {
    error = null;
    busy = true;
    try {
      await f();
      await look();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  $effect(() => {
    waiting = put;
    look();
    const timer = setInterval(look, 2000);
    const off = onEvent('cloud-changed', isObject, () => look());
    return () => {
      clearInterval(timer);
      off();
    };
  });

  /** The copy whose Remove waits for a second yes: this Library does not have it. */
  let asking = $state<string | null>(null);
  function remove(i: CloudItem) {
    if (!i.in_library && asking !== i.name) {
      asking = i.name;
      return;
    }
    asking = null;
    run(() => cloudApi.remove(i.name));
  }
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-labelledby="cloud-h">
  <header>
    <h2 id="cloud-h"><Icon name="cloud" size={16} />{CLOUD_TITLE}</h2>
    {#if st?.on && st.items?.length}<span class="caption tnum">{formatBytes(used)} in iCloud</span>{/if}
    <span class="spacer"></span>
    <button onclick={onclose}>Done</button>
  </header>
  {#if error}<p class="warn" role="alert"><Icon name="warning" size={14} /><span>{error}</span></p>{/if}

  <div class="main">
    {#if !st}
      <p class="caption muted">Looking in iCloud…</p>
    {:else if !st.on}
      <div class="state">
        <Icon name="cloud" size={24} />
        <p>{CLOUD_ABOUT}</p>
        <p class="caption">{CLOUD_KEPT}</p>
        <button class="primary" disabled={busy} onclick={() => run(() => cloudApi.enable(true))}>{put ? `Turn On and Copy “${put.title}”` : 'Turn On'}</button>
      </div>
    {:else if !st.ready}
      <div class="state" role="status"><p>{CLOUD_OFF}</p></div>
    {:else}
      <ul>
        {#each st.items ?? [] as i (i.name)}
          <li>
            <Icon name={i.problem ? 'warning' : i.mine ? 'display' : 'devices'} size={16} />
            <div class="what">
              <span class="name" title={i.title}>{i.title}</span>
              <span class={['caption tnum', { bad: !!i.problem }]}>{#if asking === i.name}{CLOUD_REMOVE_ASK}{:else}{i.created_at ? `${whenLabel(i.created_at)} · ` : ''}{cloudItemText(i)}{/if}</span>
              {#if otherCopyText(i.other) && asking !== i.name}<span class="caption">{otherCopyText(i.other)}</span>{/if}
            </div>
            {#if asking === i.name}
              <button onclick={() => (asking = null)}>Keep</button>
            {:else if i.usable && !i.in_library}
              <button class="primary" disabled={busy || !!running} onclick={() => run(() => cloudApi.take(i.name))}>{COPY_HERE}</button>
            {/if}
            <button disabled={busy || !!running} aria-label={`Remove “${i.title}” from iCloud`} onclick={() => remove(i)}>{asking === i.name ? 'Delete' : 'Remove'}</button>
          </li>
        {:else}
          <li class="none">
            <div class="what">
              <span>No copies in iCloud.</span>
              <span class="caption">Select a recording and choose Copy to iCloud, or do the same on another device.</span>
            </div>
          </li>
        {/each}
      </ul>
      <p class="caption note">{CLOUD_KEPT}</p>
    {/if}
  </div>

  <footer>
    {#if running}
      <span class="caption sel tnum" role="status">{running.op === 'put' ? 'Preparing' : 'Copying'} “{running.title}”{running.total_bytes ? ` · ${formatBytes(running.done_bytes)} of ${formatBytes(running.total_bytes)}` : ''}</span>
      <progress max={running.total_bytes || 1} value={running.done_bytes} aria-label="Copy progress"></progress>
      <button onclick={() => run(() => cloudApi.cancel())}>Cancel</button>
    {:else if st?.on}
      <span class="caption sel" role="status">{said ?? ''}</span>
      <button disabled={busy} onclick={() => run(() => cloudApi.enable(false))}>Turn Off</button>
    {/if}
  </footer>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: #0004;
  }
  .sheet {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(560px, 94vw);
    height: min(440px, 90vh);
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    background: var(--window-bg, var(--bg));
    box-shadow: 0 12px 40px #0006;
    overflow: hidden;
  }
  header,
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 16px;
  }
  header {
    border-bottom: 1px solid var(--separator);
  }
  footer:not(:empty) {
    border-top: 1px solid var(--separator);
  }
  footer:empty {
    display: none;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 14px;
  }
  .spacer,
  .sel {
    flex: 1;
    min-width: 0;
  }
  .warn {
    margin: 8px 16px 0;
  }
  .main {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 8px 16px;
    display: flex;
    flex-direction: column;
  }
  .state {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 10px;
    padding: 16px;
    text-align: center;
  }
  .state p {
    margin: 0;
    max-width: 420px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 0;
    border-bottom: 1px solid var(--separator);
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    margin: 10px 0 4px;
  }
  .bad {
    color: var(--red);
  }
  progress {
    width: 140px;
  }
</style>
