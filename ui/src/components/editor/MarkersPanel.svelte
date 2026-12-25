<script lang="ts">
  import { tick } from 'svelte';
  import Icon from '../Icon.svelte';
  import { formatTime, type Chapters, type TimelineMarker } from '../../lib/editor.ts';

  let {
    markers,
    chapters,
    focus,
    onadd,
    onrename,
    ondelete,
    onseek,
    onclose,
  }: {
    markers: TimelineMarker[];
    chapters: Chapters;
    /** The marker whose name field takes the keyboard, when it changes. */
    focus: string | null;
    onadd: () => void;
    onrename: (id: string, label: string) => void;
    ondelete: (id: string) => void;
    onseek: (tl: number) => void;
    onclose: () => void;
  } = $props();

  let list = $state<HTMLElement>();
  let copied = $state(false);
  let error = $state<string | null>(null);

  $effect(() => {
    const id = focus;
    if (!id) return;
    void tick().then(() => list?.querySelector<HTMLInputElement>(`[data-marker="${CSS.escape(id)}"]`)?.focus());
  });

  async function copy() {
    error = null;
    try {
      await navigator.clipboard.writeText(chapters.text);
      copied = true;
      setTimeout(() => (copied = false), 2000);
    } catch (e) {
      error = String(e);
    }
  }

  function onkeydown(e: KeyboardEvent) {
    e.stopPropagation();
    const input = (e.target as HTMLElement | null)?.tagName === 'INPUT';
    if (e.key === 'Escape') onclose();
    else if (e.key === 'Enter' && input) (e.target as HTMLElement).blur();
  }
</script>

<div class="panel" role="dialog" aria-label="Markers and Chapters" tabindex="-1" {onkeydown}>
  <header>
    <h2>Markers and Chapters</h2>
    <button class="plain close" aria-label="Close" onclick={onclose}>✕</button>
  </header>
  {#if markers.length}
    <ul bind:this={list}>
      {#each markers as m (`${m.id}@${m.tl_ns}`)}
        <li>
          <button class="plain tnum time" title="Go to this marker" onclick={() => onseek(m.tl_ns)}>{formatTime(m.tl_ns)}</button>
          <input
            type="text"
            data-marker={m.id}
            value={m.label ?? ''}
            placeholder="Name"
            maxlength="100"
            aria-label="Name of the marker at {formatTime(m.tl_ns)}"
            onchange={(e) => onrename(m.id, e.currentTarget.value)}
          />
          <button class="plain" aria-label="Delete the marker at {formatTime(m.tl_ns)}" title="Delete" onclick={() => ondelete(m.id)}><Icon name="trash" size={13} /></button>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="caption">No markers yet. Press M to add one at the playhead.</p>
  {/if}
  <p class="caption" role="status">
    {#if error}
      <span class="err">{error}</span>
    {:else if !chapters.text}
      Named markers become chapters you can paste into a video’s description.
    {:else if !chapters.youtube}
      YouTube shows chapters when there are at least three, each 10 seconds or longer.
    {:else}
      Paste the chapters into the video’s description.
    {/if}
  </p>
  <div class="actions">
    <button onclick={onadd}>Add at Playhead</button>
    <button class="primary" disabled={!chapters.text} onclick={copy}>{copied ? 'Copied' : 'Copy Chapters'}</button>
  </div>
</div>

<style>
  .panel {
    position: absolute;
    right: 12px;
    bottom: calc(100% + 6px);
    width: 340px;
    padding: 10px 12px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--window);
    border-radius: 10px;
    box-shadow: var(--shadow-pop);
    z-index: 20;
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h2 {
    margin: 0;
    font-size: 13px;
  }
  .close {
    min-height: 18px;
    padding: 0 4px;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 260px;
    overflow-y: auto;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 0;
  }
  .time {
    width: 62px;
    flex: none;
  }
  li input {
    flex: 1;
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .err {
    color: var(--red, #d93025);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
