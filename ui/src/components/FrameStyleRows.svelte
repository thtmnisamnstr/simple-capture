<script lang="ts">
  import { FRAME_MAX, frameWith } from '../lib/editor.ts';
  import type { FrameStyle } from '../lib/types.ts';

  let { frame, onchange }: { frame: FrameStyle | null; onchange: (frame: FrameStyle | null, control: string) => void } = $props();

  const ROWS = [
    ['padding_1080', 'Space around', FRAME_MAX.padding_1080, 5],
    ['radius_1080', 'Round corners', FRAME_MAX.radius_1080, 2],
    ['shadow', 'Shadow', FRAME_MAX.shadow, 0.05],
  ] as const;
</script>

{#each ROWS as [key, label, max, step] (key)}
  <div class="grow">
    <span class="glabel">{label}</span>
    <span class="gcontrol">
      <input
        type="range"
        min="0"
        {max}
        {step}
        aria-label={label}
        aria-valuetext="{Math.round(((frame?.[key] ?? 0) / max) * 100)}%"
        value={frame?.[key] ?? 0}
        oninput={(e) => onchange(frameWith(frame, { [key]: Number(e.currentTarget.value) }), key)}
      />
    </span>
  </div>
{/each}

<style>
  input[type='range'] {
    width: 130px;
  }
</style>
