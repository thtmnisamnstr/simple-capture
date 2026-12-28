<script lang="ts">
  import type { Snippet } from 'svelte';
  import { borrowFocus } from '../lib/focus.ts';

  let {
    kind,
    role = 'dialog',
    label,
    labelledby,
    width,
    height,
    onclose,
    children,
  }: {
    kind: 'ask' | 'sheet' | 'hanging';
    role?: 'dialog' | 'alertdialog';
    label?: string;
    labelledby?: string;
    width: number;
    height?: number;
    onclose: () => void;
    children: Snippet;
  } = $props();

  /** The backdrop has no element: a click on it lands on the dialog, outside its box. */
  function outside(e: MouseEvent) {
    const el = e.currentTarget as Element;
    const r = el.getBoundingClientRect();
    return e.target === el && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom);
  }
  let pressedOutside = false;
</script>

<dialog
  class={kind}
  {role}
  aria-modal="true"
  aria-label={label}
  aria-labelledby={labelledby}
  tabindex="-1"
  style:width="min({width}px, 94vw)"
  style:height={height && `min(${height}px, 90vh)`}
  oncancel={(e) => {
    e.preventDefault();
    onclose();
  }}
  onpointerdown={(e) => (pressedOutside = outside(e))}
  onclick={(e) => pressedOutside && outside(e) && onclose()}
  {@attach borrowFocus}
>
  {@render children()}
</dialog>

<style>
  dialog {
    inset: auto;
    left: 50%;
    max-width: none;
    max-height: none;
    margin: 0;
    padding: 0;
    border: none;
    border-radius: 12px;
    outline: none;
    color: inherit;
    background: var(--window);
    box-shadow: 0 12px 40px #0006;
    overflow: visible;
  }
  dialog::backdrop {
    background: #0004;
  }
  .ask {
    top: 30%;
    transform: translate(-50%, -30%);
    padding: 16px;
  }
  .sheet {
    top: 50%;
    transform: translate(-50%, -50%);
    overflow: hidden;
  }
  .sheet,
  .hanging {
    display: flex;
    flex-direction: column;
  }
  .hanging {
    top: 52px;
    transform: translateX(-50%);
    max-height: calc(100vh - 70px);
    border-radius: 0 0 12px 12px;
    box-shadow: var(--shadow-pop);
  }
</style>
