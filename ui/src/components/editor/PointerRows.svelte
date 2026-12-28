<script lang="ts">
  import { POINTER_SIZE, pointerOf, type EditOp, type PointerStyle } from '../../lib/editor.ts';

  let { style, knowsClicks, onedit }: { style: PointerStyle | undefined; knowsClicks: boolean; onedit: (op: EditOp, coalesce?: string) => void } = $props();

  const now = $derived(pointerOf(style));
  const CLICKS = [
    ['none', 'None'],
    ['ring', 'Ring'],
    ['press', 'Press'],
  ] as const;

  function set(change: Partial<PointerStyle>, coalesce?: string) {
    onedit({ op: 'set_pointer', style: { ...now, ...change } }, coalesce);
  }
</script>

<div class="group">
  <div class="grow">
    <label class="glabel" for="pointer-shown">Show the pointer</label>
    <span class="gcontrol"><input id="pointer-shown" type="checkbox" class="switch" checked={now.shown} onchange={(e) => set({ shown: e.currentTarget.checked })} /></span>
  </div>
  {#if now.shown}
    <div class="grow">
      <span class="glabel">Size</span>
      <span class="gcontrol">
        <input
          type="range"
          min={POINTER_SIZE.min}
          max={POINTER_SIZE.max}
          step="0.25"
          value={now.size}
          aria-label="Pointer size"
          aria-valuetext="{now.size} times"
          oninput={(e) => set({ size: Number(e.currentTarget.value) }, 'pointer-size')}
          ondblclick={() => set({ size: 1 })}
        />
        <span class="muted tnum">{now.size}×</span>
      </span>
    </div>
    <div class="grow">
      <label class="glabel" for="pointer-smooth">Smooth movement</label>
      <span class="gcontrol"><input id="pointer-smooth" type="checkbox" class="switch" checked={now.smooth} onchange={(e) => set({ smooth: e.currentTarget.checked })} /></span>
    </div>
    <div class="grow">
      <label class="glabel" for="pointer-still">Hide while it rests</label>
      <span class="gcontrol"><input id="pointer-still" type="checkbox" class="switch" checked={now.hide_still} onchange={(e) => set({ hide_still: e.currentTarget.checked })} /></span>
    </div>
  {/if}
  {#if knowsClicks}
    <div class="grow">
      <span class="glabel">Clicks</span>
      <span class="gcontrol">
        <span class="segmented" role="radiogroup" aria-label="How clicks show">
          {#each CLICKS as [value, label] (value)}
            <button role="radio" aria-checked={now.click === value} disabled={value === 'press' && !now.shown} onclick={() => set({ click: value })}>{label}</button>
          {/each}
        </span>
      </span>
    </div>
  {/if}
</div>

<style>
  input[type='range'] {
    width: 110px;
  }
</style>
