<script lang="ts">
  // The words over a phone camera's placeholder (ADR-088), in the Preview window's bubble and the
  // editor's stand-in alike. Place it inside a positioned box the size of the bubble.
  import { phoneBubbleText, type StagePhone } from '../lib/capture.ts';

  let { phone }: { phone: StagePhone | null | undefined } = $props();
  const text = $derived(phoneBubbleText(phone));
</script>

{#if text}
  <span class="phone-label" role="img" aria-label={text.note ? `${text.title}, ${text.note}` : text.title}>
    <span class="phone-name">{text.title}</span>
    {#if text.note}<span class="phone-note">{text.note}</span>{/if}
  </span>
{/if}

<style>
  .phone-label {
    position: absolute;
    left: 12%;
    right: 12%;
    bottom: 14%;
    display: flex;
    flex-direction: column;
    align-items: center;
    pointer-events: none;
    color: #f2f2f7;
    font-size: clamp(9px, 0.75rem, 13px);
    line-height: 1.2;
    text-align: center;
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.6);
  }
  .phone-name {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .phone-note {
    opacity: 0.75;
  }
</style>
