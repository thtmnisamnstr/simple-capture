<script lang="ts">
  import type { Snippet } from 'svelte';
  import { remember, remembered } from '../../lib/remembered.ts';
  import Icon from '../Icon.svelte';

  let {
    id,
    title,
    summary = '',
    onopen,
    children,
  }: {
    /** Remembered as open or closed under this name. */
    id: string;
    title: string;
    /** What is set in it, for while it is closed. */
    summary?: string;
    onopen?: (open: boolean) => void;
    children: Snippet;
  } = $props();

  const key = $derived(`sc.editor.section.${id}`);
  let open = $derived(remembered(key) === '1');

  $effect(() => onopen?.(open));

  function toggle() {
    open = !open;
    remember(key, open ? '1' : '0');
  }
</script>

<section>
  <button class="plain head" aria-expanded={open} onclick={toggle}>
    <span class={['mark', { open }]}><Icon name="chevron" size={11} /></span>
    <span class="title">{title}</span>
    <span class="muted caption sum">{summary}</span>
  </button>
  {#if open}<div class="in">{@render children()}</div>{/if}
</section>

<style>
  .head {
    display: flex;
    width: 100%;
    justify-content: flex-start;
    gap: 5px;
    padding: 3px 6px 3px 2px;
  }
  .mark {
    display: inline-flex;
    transition: transform 120ms ease;
  }
  .mark.open {
    transform: rotate(90deg);
  }
  @media (prefers-reduced-motion: reduce) {
    .mark {
      transition: none;
    }
  }
  .title {
    font-weight: 600;
    font-size: 12px;
    white-space: nowrap;
  }
  .sum {
    margin-left: auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .in {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 6px;
  }
</style>
