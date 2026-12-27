<script lang="ts">
  import { ADJUSTMENTS, FILTERS, lookOf, lookWith, nameIn, type Look } from '../../lib/effects.ts';
  import SliderRow from './SliderRow.svelte';

  let {
    look,
    strip,
    onchange,
    onall,
  }: {
    look: Look | null;
    /** One picture with every filter on it side by side, the plain one first. */
    strip: string | null;
    onchange: (look: Look | null, coalesce?: string) => void;
    /** Gives every clip this look. */
    onall?: () => void;
  } = $props();

  const l = $derived(lookOf(look));
  const signed = (v: number) => (v > 0 ? `+${Math.round(v * 100)}` : `${Math.round(v * 100)}`).replace('-', '−');
  const TILE = { w: 72, h: 48 };
  const cells = FILTERS.length + 1;
</script>

{#snippet tile(i: number, id: string | null, name: string)}
  <button class="tile" role="radio" aria-checked={(l.filter ?? null) === id} aria-label={name} onclick={() => onchange(lookWith(look, { filter: id, strength: 1 }))}>
    <span
      class="pic"
      style:width="{TILE.w}px"
      style:height="{TILE.h}px"
      style:background-image={strip ? `url("${strip}")` : undefined}
      style:background-size="{cells * TILE.w}px {TILE.h}px"
      style:background-position="-{i * TILE.w}px 0"
    ></span>
    <span class="name">{name}</span>
  </button>
{/snippet}

<div class="tiles" role="radiogroup" aria-label="Filter">
  {@render tile(0, null, 'None')}
  {#each FILTERS as f, i (f.id)}{@render tile(i + 1, f.id, f.name)}{/each}
</div>
{#if l.filter && !nameIn(FILTERS, l.filter)}
  <p class="caption muted note">This filter is from a newer version. It is kept, but doesn't show here.</p>
{/if}
<div class="group">
  {#if l.filter}
    <SliderRow label="Filter strength" value={l.strength} reset={1} oninput={(strength) => onchange(lookWith(look, { strength }), 'look-strength')} />
  {/if}
  {#each ADJUSTMENTS as [key, label, min] (key)}
    <SliderRow {label} {min} value={l[key]} reset={0} shown={signed(l[key])} oninput={(v) => onchange(lookWith(look, { [key]: v }), `look-${key}`)} />
  {/each}
</div>
<div class="actions">
  <button disabled={!look} onclick={() => onchange(null)}>Reset</button>
  {#if onall}<button onclick={onall}>Use on All Clips</button>{/if}
</div>

<style>
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    padding: 0;
    min-width: 0;
    box-shadow: none;
    background: none;
  }
  .pic {
    border-radius: 6px;
    background-color: var(--fill);
    background-repeat: no-repeat;
    box-shadow: inset 0 0 0 0.5px rgba(0, 0, 0, 0.25);
  }
  .tile[aria-checked='true'] .pic {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .tile[aria-checked='true'] .name {
    color: var(--accent-ink);
    font-weight: 600;
  }
  .name {
    font-size: 10px;
    max-width: 72px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    padding: 0 4px;
  }
  .actions {
    display: flex;
    gap: 6px;
  }
</style>
