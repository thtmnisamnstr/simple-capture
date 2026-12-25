<script lang="ts">
  import { hostOs } from '../../lib/format.ts';
  import { shortcutsApi, shownKeys } from '../../lib/shortcuts.ts';

  let { onadd }: { onadd: (keys: string) => void } = $props();
  let waiting = $state(false);

  $effect(() => {
    if (!waiting) return;
    shortcutsApi.pause(true).catch(() => undefined);
    const press = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      const keys = shownKeys(e, hostOs() === 'macos');
      if (!keys) return;
      waiting = false;
      onadd(keys);
    };
    const stop = () => (waiting = false);
    window.addEventListener('keydown', press, true);
    window.addEventListener('pointerdown', stop);
    window.addEventListener('blur', stop);
    return () => {
      window.removeEventListener('keydown', press, true);
      window.removeEventListener('pointerdown', stop);
      window.removeEventListener('blur', stop);
      shortcutsApi.pause(false).catch(() => undefined);
    };
  });
</script>

{#if waiting}
  <button class="add">Press the shortcut… (click to cancel)</button>
{:else}
  <button class="add" onclick={() => (waiting = true)}>Add Shortcut…</button>
{/if}
{#if waiting}
  <p class="hint" role="status">If the system uses the keys itself, add text and type them.</p>
{/if}

<style>
  .add {
    width: 100%;
    margin-top: 6px;
  }
  .hint {
    margin: 6px 2px 0;
    font-size: 11px;
    color: var(--text-2, inherit);
  }
</style>
