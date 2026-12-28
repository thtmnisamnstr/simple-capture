<script lang="ts">
  import type { Snippet } from 'svelte';
  import { borrowFocus } from '../../lib/focus.ts';

  let {
    title,
    width = 340,
    top = false,
    closable = true,
    stage,
    onkey,
    onclose,
    children,
  }: {
    title: string;
    width?: number;
    top?: boolean;
    closable?: boolean;
    /** Changes when the pressed button may go or turn off, which loses the keyboard. */
    stage?: unknown;
    /** Sees each key first; `true` keeps it from the editor. */
    onkey?: (e: KeyboardEvent) => boolean | void;
    onclose: () => void;
    children: Snippet;
  } = $props();

  let panel = $state<HTMLElement>();
  let room = $state<number>();

  export function focus() {
    panel?.focus();
  }

  /** The panel stands on the timeline, so what is above the timeline is all it can use. */
  $effect(() => {
    const below = panel?.offsetParent;
    if (top || !below) return;
    const sizes = new ResizeObserver(() => (room = below.getBoundingClientRect().top - 14));
    sizes.observe(below);
    sizes.observe(document.documentElement);
    return () => sizes.disconnect();
  });

  $effect(() => {
    void stage;
    const at = document.activeElement;
    if (at === document.body || at?.matches(':disabled')) focus();
  });

  /** The editor's own keys go on working until a control in the panel has the keyboard. */
  function onkeydown(e: KeyboardEvent) {
    const taken = onkey?.(e) || e.key === 'Escape' || e.target !== panel;
    if (e.key === 'Escape' && closable) onclose();
    if (taken) e.stopPropagation();
  }
</script>

<div class={['panel', { top }]} style:width="{width}px" style:max-height={room && `${room}px`} role="dialog" aria-label={title} tabindex="-1" bind:this={panel} {onkeydown} {@attach borrowFocus}>
  <header>
    <h2>{title}</h2>
    {#if closable}<button class="plain close" aria-label="Close" onclick={onclose}>✕</button>{/if}
  </header>
  {@render children()}
</div>

<style>
  .panel {
    position: absolute;
    right: 12px;
    bottom: calc(100% + 6px);
    padding: 10px 12px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow-y: auto;
    background: var(--window);
    border-radius: 10px;
    box-shadow: var(--shadow-pop);
    z-index: 20;
    outline: none;
  }
  .top {
    position: fixed;
    top: 58px;
    bottom: auto;
    max-height: calc(100vh - 70px);
    z-index: 30;
  }
  header {
    position: sticky;
    top: -10px;
    margin: -10px -12px 0;
    padding: 10px 12px 0;
    background: var(--window);
    z-index: 1;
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
  .panel :global(ul) {
    margin: 0;
    padding: 0;
    list-style: none;
    overflow-y: auto;
  }
  .panel :global(.row) {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .panel :global(.row label) {
    width: 84px;
    flex: none;
  }
  .panel :global(.row select) {
    flex: 1;
    min-width: 0;
  }
  .panel :global(.actions) {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .panel :global(.err) {
    color: var(--red);
  }
</style>
