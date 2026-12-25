<script lang="ts">
  let { ondown }: { ondown: (e: PointerEvent, corner: [number, number]) => void } = $props();
</script>

{#each [[-1, -1], [1, -1], [-1, 1], [1, 1]] as [x, y] (`${x},${y}`)}
  <span style:left={x < 0 ? '0' : '100%'} style:top={y < 0 ? '0' : '100%'} role="presentation" onpointerdown={(e) => ondown(e, [x, y])}></span>
{/each}

<style>
  span {
    position: absolute;
    width: 10px;
    height: 10px;
    margin: -5px 0 0 -5px;
    border-radius: 50%;
    background: #fff;
    border: 1px solid rgba(0, 0, 0, 0.4);
    cursor: nwse-resize;
  }
</style>
