<script lang="ts">
  import { formatTime, type ItemRow } from '../../lib/editor.ts';

  let { rows, name, one, onselect }: { rows: ItemRow[]; name: string; one: string; onselect: (id: string) => void } = $props();
</script>

{#if rows.length}
  <h2>On the Timeline</h2>
  <div class="group" role="group" aria-label={name}>
    {#each rows as r (r.id)}
      <button
        class="grow"
        aria-label="{r.label}, {r.at === null ? 'not on the timeline' : `at ${formatTime(r.at)}`}"
        title="Selects this {one}"
        onclick={() => onselect(r.id)}
      >
        <span class="glabel">{r.label}</span>
        <span class="gcontrol muted tnum">{r.at === null ? 'Not on the timeline' : formatTime(r.at)}</span>
      </button>
    {/each}
  </div>
{/if}

<style>
  h2 {
    margin: 6px 0 -4px 10px;
  }
  button {
    width: 100%;
    border-radius: 0;
    box-shadow: none;
    background: transparent;
    justify-content: space-between;
  }
  button:focus-visible {
    box-shadow: inset var(--focus-ring);
  }
</style>
