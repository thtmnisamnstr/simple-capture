<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import { editor, findStickers, type StickerGroup } from '../../lib/editor.ts';
  import { scUrl } from '../../lib/format.ts';
  import Modal from '../Modal.svelte';

  let { onadd, onclose }: { onadd: (id: string) => void; onclose: () => void } = $props();

  let groups = $state.raw<StickerGroup[] | null>(null);
  let text = $state('');
  let error = $state<string | null>(null);
  const found = $derived(findStickers(groups ?? [], text));
  const src = (id: string) => `${scUrl('sticker')}/${encodeURIComponent(id)}.png`;

  $effect(() => {
    editor
      .stickers()
      .then((g) => (groups = g))
      .catch((e) => (error = errorText(e)));
  });

  function add(id: string) {
    onadd(id);
    onclose();
  }
</script>

<Modal kind="sheet" label="Add a Sticker" width={520} height={520} {onclose}>
  <div class="sheet">
    <header>
      <h1>Add a Sticker</h1>
      <!-- svelte-ignore a11y_autofocus -->
      <input type="search" placeholder="Search" aria-label="Search stickers and emoji" autofocus bind:value={text} onkeydown={(e) => e.key === 'Enter' && found[0] && add(found[0].items[0].id)} />
    </header>
    <div class="list">
      {#each found as g (g.group)}
        <section aria-label={g.group}>
          <h2>{g.group}</h2>
          <div class="grid">
            {#each g.items as s (s.id)}
              <button class="plain one" title={s.name} aria-label={s.name} onclick={() => add(s.id)}><img src={src(s.id)} alt="" loading="lazy" decoding="async" draggable="false" /></button>
            {/each}
          </div>
        </section>
      {:else}
        <p class="empty">{error ?? (groups ? 'Nothing is called that.' : 'Loading…')}</p>
      {/each}
    </div>
    <footer><button onclick={onclose}>Cancel</button></footer>
  </div>
</Modal>

<style>
  .sheet {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 14px 16px 10px;
  }
  h1 {
    margin: 0;
  }
  header input {
    width: 200px;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    margin: 0 16px;
    padding: 4px 8px 8px;
    border-radius: 8px;
    background: var(--fill);
  }
  section {
    content-visibility: auto;
    contain-intrinsic-size: auto 600px;
  }
  h2 {
    margin: 8px 0 4px 4px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(46px, 1fr));
    gap: 2px;
  }
  .one {
    height: 46px;
    padding: 6px;
    display: grid;
    place-items: center;
  }
  img {
    width: 34px;
    height: 34px;
    object-fit: contain;
  }
  .empty {
    color: var(--label-2);
    padding: 12px;
  }
  footer {
    display: flex;
    justify-content: flex-end;
    padding: 12px 16px;
  }
</style>
