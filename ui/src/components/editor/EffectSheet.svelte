<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import { SOUND_EFFECTS } from '../../lib/effects.ts';
  import { scUrl } from '../../lib/format.ts';
  import Icon from '../Icon.svelte';
  import Modal from '../Modal.svelte';

  let { onadd, onclose }: { onadd: (id: string) => void; onclose: () => void } = $props();

  let chosen = $state<string | null>(null);
  let playing = $state<string | null>(null);
  let error = $state<string | null>(null);
  let sound: AudioContext | null = null;
  let source: AudioBufferSourceNode | null = null;
  const known = new Map<string, AudioBuffer>();
  let gone = false;

  $effect(() => () => {
    gone = true;
    source?.stop();
    void sound?.close();
  });

  async function play(id: string) {
    const again = playing === id;
    source?.stop();
    source = null;
    playing = null;
    if (again) return;
    error = null;
    playing = id;
    try {
      sound ??= new AudioContext();
      let heard = known.get(id);
      if (!heard) {
        const r = await fetch(`${scUrl('sfx')}/${id}.wav`);
        if (!r.ok) throw new Error('This sound can’t be played.');
        heard = await sound.decodeAudioData(await r.arrayBuffer());
        known.set(id, heard);
      }
      if (gone || playing !== id) return;
      const node = sound.createBufferSource();
      node.buffer = heard;
      node.connect(sound.destination);
      node.onended = () => {
        if (source === node) playing = null;
      };
      source = node;
      node.start();
    } catch (e) {
      if (playing === id) playing = null;
      error = errorText(e);
    }
  }

  function add(id: string | null) {
    if (!id) return;
    onadd(id);
    onclose();
  }
</script>

<Modal kind="sheet" label="Add a Sound Effect" width={420} {onclose}>
  <h1>Add a Sound Effect</h1>
  <div class="list" role="listbox" aria-label="Sound effects">
    {#each SOUND_EFFECTS as s (s.id)}
      <div class="item" role="option" aria-selected={chosen === s.id} tabindex="-1">
        <button class="plain icon" aria-label={playing === s.id ? `Stop ${s.name}` : `Play ${s.name}`} onclick={() => void play(s.id)}><Icon name={playing === s.id ? 'pause' : 'play'} size={12} /></button>
        <button class="plain name" onclick={() => ((chosen = s.id), void play(s.id))} ondblclick={() => add(s.id)}>{s.name}</button>
      </div>
    {/each}
  </div>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
  <footer>
    <button onclick={onclose}>Cancel</button>
    <button class="primary" disabled={!chosen} onclick={() => add(chosen)}>Add at Playhead</button>
  </footer>
</Modal>

<style>
  h1 {
    margin: 14px 16px 8px;
  }
  .list {
    margin: 0 16px;
    max-height: 320px;
    overflow-y: auto;
    border-radius: 8px;
    background: var(--fill);
    padding: 4px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 4px;
    border-radius: 6px;
    padding: 1px 4px;
  }
  .item[aria-selected='true'] {
    background: var(--accent);
    color: #fff;
  }
  .item[aria-selected='true'] button {
    color: inherit;
  }
  .name {
    flex: 1;
    justify-content: flex-start;
    text-align: left;
  }
  .err {
    margin: 8px 20px 0;
    color: var(--red);
  }
  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 14px 16px;
  }
</style>
