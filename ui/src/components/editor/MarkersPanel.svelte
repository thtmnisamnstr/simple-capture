<script lang="ts">
  import { tick } from 'svelte';
  import { errorText } from '../../lib/api.ts';
  import Icon from '../Icon.svelte';
  import EditorPanel from './EditorPanel.svelte';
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
  let panel = $state<EditorPanel>();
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
      error = errorText(e);
    }
  }

  function onkey(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') panel?.focus();
  }
</script>

<EditorPanel title="Markers and Chapters" bind:this={panel} {onkey} {onclose}>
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
</EditorPanel>

<style>
  ul {
    max-height: 260px;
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
</style>
