<script lang="ts">
  import type { SocialApp } from '../../lib/editor.ts';

  let { apps }: { apps: SocialApp[] } = $props();
</script>

<svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
  {#each apps as a (a.id)}
    {#each a.covered as r, i (i)}<rect x={r.x} y={r.y} width={r.w} height={r.h} />{/each}
  {/each}
</svg>
{#if apps.length === 1}<span class="name">{apps[0].name} covers this</span>{/if}

<style>
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0.42;
    fill: #ff2d55;
    shape-rendering: crispEdges;
  }
  .name {
    position: absolute;
    top: 8px;
    left: 0;
    right: 0;
    text-align: center;
    font-size: 11px;
    font-weight: 600;
    color: #fff;
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.6);
  }
</style>
