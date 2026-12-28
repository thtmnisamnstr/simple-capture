<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import { editor, keptTakeText, type KeptTake } from '../../lib/editor.ts';

  let { take, onchange }: { take: KeptTake; onchange: () => void } = $props();

  let busy = $state<'adding' | 'deleting' | null>(null);
  let asking = $state(false);
  let error = $state<string | null>(null);

  async function act(what: 'adding' | 'deleting') {
    busy = what;
    error = null;
    try {
      await (what === 'adding' ? editor.takeAdd() : editor.takeDelete());
    } catch (e) {
      error = errorText(e);
    }
    busy = null;
    asking = false;
    onchange();
  }
</script>

<div class="kept" role="status">
  {#if asking}
    <span>Delete this {take.voice ? 'voice-over' : 'take'}? This can't be undone.</span>
    <button class="link" disabled={!!busy} onclick={() => void act('deleting')}>Delete</button>
    <button class="link" disabled={!!busy} onclick={() => (asking = false)}>Keep</button>
  {:else}
    <span>{error ?? keptTakeText(take)}</span>
    <button class="link" disabled={!!busy} onclick={() => void act('adding')}>{busy === 'adding' ? 'Adding…' : take.voice ? 'Add Voice-over' : 'Add Take'}</button>
    <button class="link" disabled={!!busy} onclick={() => (asking = true)}>Delete…</button>
  {/if}
</div>

<style>
  .kept {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 12px;
    border-top: 1px solid var(--separator);
  }
</style>
