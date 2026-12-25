<script lang="ts">
  import { onMount } from 'svelte';
  import { errorText } from '../../lib/api.ts';
  import { whenLabel } from '../../lib/appinfo.ts';
  import { editor, formatTime, type DocUpdate, type Version } from '../../lib/editor.ts';
  import EditorPanel from './EditorPanel.svelte';

  let { onrestore, onclose }: { onrestore: (u: DocUpdate) => void; onclose: () => void } = $props();

  let versions = $state<Version[] | null>(null);
  let error = $state<string | null>(null);

  onMount(() => {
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
</script>

<EditorPanel title="Earlier Versions" width={320} top {onclose}>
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
</EditorPanel>

<style>
  ul {
    max-height: 300px;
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
</style>
