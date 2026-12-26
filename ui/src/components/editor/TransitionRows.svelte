<script lang="ts">
  import type { Clip, EditOp } from '../../lib/editor.ts';
  import { TRANSITIONS, TRANSITION_LEN, type Transition } from '../../lib/transitions.ts';

  let {
    clips,
    all,
    onedit,
  }: {
    /** The selected clips that follow another one. */
    clips: Clip[];
    /** Every clip that follows another one. */
    all: Clip[];
    onedit: (op: EditOp, coalesce?: string) => void;
  } = $props();

  const shared = $derived(clips.every((c) => c.transition?.kind === clips[0].transition?.kind) ? (clips[0].transition ?? null) : null);
  const mixed = $derived(!shared && clips.some((c) => c.transition));
  const known = $derived(!shared || TRANSITIONS.some(([k]) => k === shared.kind));
  const same = $derived(all.every((c) => c.transition?.kind === shared?.kind && c.transition?.len_ns === shared?.len_ns));

  const ids = (of: Clip[]) => of.map((c) => c.id);
  const set = (of: Clip[], transition: Transition | null, coalesce?: string) => onedit({ op: 'set_transition', ids: ids(of), transition }, coalesce);
</script>

<h2>From the Clip Before</h2>
<div class="group">
  <div class="grow">
    <span class="glabel">Transition</span>
    <span class="gcontrol">
      <select
        aria-label="Transition"
        value={mixed ? 'mixed' : known ? (shared?.kind ?? 'none') : 'other'}
        onchange={(e) => {
          const kind = e.currentTarget.value;
          set(clips, kind === 'none' ? null : { kind, len_ns: shared?.len_ns ?? TRANSITION_LEN.start });
        }}
      >
        <option value="none">None</option>
        {#each TRANSITIONS as [kind, label] (kind)}<option value={kind}>{label}</option>{/each}
        {#if mixed}<option value="mixed" disabled>Different Ones</option>{/if}
        {#if !known}<option value="other" disabled>From a Newer Version</option>{/if}
      </select>
    </span>
  </div>
  {#if shared}
    <div class="grow">
      <span class="glabel">Length</span>
      <span class="gcontrol">
        <input
          type="range"
          min={TRANSITION_LEN.min}
          max={TRANSITION_LEN.max}
          step={100_000_000}
          value={shared.len_ns}
          aria-label="Transition length"
          oninput={(e) => set(clips, { ...shared, len_ns: Number(e.currentTarget.value) }, 'transition-len')}
        />
        <span class="num tnum">{(shared.len_ns / 1e9).toFixed(1)} s</span>
      </span>
    </div>
  {/if}
</div>
{#if all.length > 1}
  <div class="actions">
    <button disabled={mixed || same} onclick={() => set(all, shared)}>Apply to All Cuts</button>
  </div>
{/if}

<style>
  h2 {
    margin: 6px 0 -4px 10px;
  }
  .gcontrol input[type='range'] {
    width: 130px;
  }
  .num {
    min-width: 38px;
    text-align: right;
    color: var(--label-2);
    font-size: 11px;
  }
</style>
