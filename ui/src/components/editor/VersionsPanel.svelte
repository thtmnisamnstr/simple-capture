<script lang="ts">
  import { onMount } from 'svelte';
  import { errorText } from '../../lib/api.ts';
  import { whenLabel } from '../../lib/appinfo.ts';
  import { editor, formatTime, type DocUpdate, type Version } from '../../lib/editor.ts';

  let { onrestore, onclose }: { onrestore: (u: DocUpdate) => void; onclose: () => void } = $props();

  let versions = $state<Version[] | null>(null);
  let error = $state<string | null>(null);
  let panel = $state<HTMLElement>();

  onMount(() => {
    panel?.focus();
    editor.versions().then(
      (v) => (versions = v),
      (e) => (error = errorText(e)),
    );
  });

  async function restore(v: Version) {
    error = null;
    try {
      onrestore(await editor.restoreVersion(v.name));
      onclose();
    } catch (e) {
      error = errorText(e);
    }
  }

  function onkeydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === 'Escape') onclose();
  }
</script>

<div class="panel" role="dialog" aria-label="Earlier Versions" tabindex="-1" bind:this={panel} {onkeydown}>
  <header>
    <h2>Earlier Versions</h2>
    <button class="plain close" aria-label="Close" onclick={onclose}>✕</button>
  </header>
  {#if versions?.length}
    <ul>
      {#each versions as v (v.name)}
        {const when = $derived(whenLabel(new Date(v.at).toISOString()))}
        <li>
          <span class="tnum">{when}</span>
          <span class="caption muted tnum">{formatTime(v.duration_ns)}</span>
          <button aria-label="Restore the version of {when}" onclick={() => restore(v)}>Restore</button>
        </li>
      {/each}
    </ul>
    <p class="caption">Restoring brings back the edits as they were then. You can undo it.</p>
  {:else if versions}
    <p class="caption">None yet. simple-capture keeps the recording as it was made, and versions along the way while you edit.</p>
  {/if}
  {#if error}<p class="caption err" role="alert">{error}</p>{/if}
</div>

<style>
  .panel {
    position: fixed;
    right: 12px;
    top: 58px;
    width: 320px;
    padding: 10px 12px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--window);
    border-radius: 10px;
    box-shadow: var(--shadow-pop);
    z-index: 30;
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h2,
  p {
    margin: 0;
  }
  h2 {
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
    max-height: 300px;
    overflow-y: auto;
  }
  li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
  }
  li button {
    margin-left: auto;
  }
  .err {
    color: var(--red, #d93025);
  }
</style>
