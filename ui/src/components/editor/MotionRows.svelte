<script lang="ts">
  import { KEY_EASINGS, MOTION_KEYS_MAX, MOVES, keyNear, poseAt, withKey, type KeyEasing, type MotionKey } from '../../lib/motion.ts';
  import type { PointF } from '../../lib/types.ts';
  import Icon from '../Icon.svelte';

  let {
    keys,
    home,
    len,
    at,
    onchange,
    onseek,
  }: {
    keys: MotionKey[];
    /** Where the item is while it doesn't move. */
    home: PointF;
    len: number;
    /** The playhead, from the item's start. */
    at: number;
    onchange: (keys: MotionKey[]) => void;
    /** Goes to a time from the item's start. */
    onseek: (at: number) => void;
  } = $props();

  const inside = $derived(at >= 0 && at <= len);
  const here = $derived(keyNear(keys, at));
  const before = $derived([...keys].reverse().find((k) => k.at_ns <= at && k !== here) ?? null);
  const after = $derived(keys.find((k) => k.at_ns > at && k !== here) ?? null);
  const governs = $derived(here ?? before);

  function add() {
    onchange(withKey(keys, Math.min(Math.max(at, 0), len), poseAt(keys, at) ?? { center_norm: { ...home }, scale: 1, rotation_deg: 0, opacity: 1 }));
  }
</script>

<div class="group">
  <div class="grow">
    <span class="glabel">Ready-made</span>
    <span class="gcontrol">
      <select
        aria-label="Ready-made moves"
        value=""
        onchange={(e) => {
          const move = MOVES.find((m) => m.id === e.currentTarget.value);
          e.currentTarget.value = '';
          if (move) onchange(move.keys(len, home));
        }}
      >
        <option value="" disabled hidden>Choose…</option>
        {#each MOVES as m (m.id)}<option value={m.id}>{m.name}</option>{/each}
      </select>
    </span>
  </div>
  <div class="grow">
    <span class="glabel">{keys.length === 0 ? 'Keyframes' : keys.length === 1 ? '1 keyframe' : `${keys.length} keyframes`}</span>
    <span class="gcontrol">
      <button class="icon" aria-label="Previous keyframe" title="Previous keyframe" disabled={!before} onclick={() => before && onseek(before.at_ns)}><span class="back"><Icon name="chevron" size={11} /></span></button>
      <button disabled={!inside || (!here && keys.length >= MOTION_KEYS_MAX)} onclick={() => (here ? onchange(keys.filter((k) => k !== here)) : add())}>{here ? 'Delete' : 'Add at Playhead'}</button>
      <button class="icon" aria-label="Next keyframe" title="Next keyframe" disabled={!after} onclick={() => after && onseek(after.at_ns)}><Icon name="chevron" size={11} /></button>
    </span>
  </div>
  {#if governs && after}
    <div class="grow">
      <span class="glabel">To the next one</span>
      <span class="gcontrol">
        <span class="segmented" role="radiogroup" aria-label="How it goes to the next keyframe">
          {#each KEY_EASINGS as [e, label] (e)}
            <button role="radio" aria-checked={governs.easing === e} onclick={() => onchange(keys.map((k) => (k === governs ? { ...k, easing: e as KeyEasing } : k)))}>{label}</button>
          {/each}
        </span>
      </span>
    </div>
  {/if}
</div>
<p class="caption muted note">
  {keys.length ? 'Go to another moment and move, resize or turn it there: that makes the next keyframe.' : 'Add a keyframe, go to another moment and move it there. It goes from one to the other by itself.'}
</p>
{#if keys.length}
  <div class="actions"><button onclick={() => onchange([])}>Keep It Still</button></div>
{/if}

<style>
  .back {
    display: inline-flex;
    transform: rotate(180deg);
  }
  .note {
    padding: 0 4px;
  }
  .actions {
    display: flex;
    gap: 6px;
  }
</style>
