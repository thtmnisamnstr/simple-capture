<script lang="ts">
  import { hexToRgba, rgbaToHex } from '../../lib/backgrounds.ts';
  import { newCutout, type Behind, type Cutout } from '../../lib/effects.ts';
  import SliderRow from './SliderRow.svelte';

  let {
    cutout,
    people,
    picture,
    under,
    onchange,
    onfile,
    onall,
  }: {
    cutout: Cutout | null;
    /** Whether people can be found here. */
    people: boolean;
    /** What was recorded, with its background still there, to choose the wall's colour on. */
    picture: string | null;
    /** What shows where the background was: "the screen", "the frame's background". */
    under: string;
    onchange: (cutout: Cutout | null, coalesce?: string) => void;
    /** Asks for a picture and copies it into the project. */
    onfile: () => Promise<string | null>;
    /** Gives every clip this background. */
    onall?: () => void;
  } = $props();

  const by = $derived(cutout?.by ?? 'none');
  const known = $derived(!cutout || by === 'person' || by === 'color');
  const behind = $derived(cutout?.behind ?? { kind: 'nothing' as const });

  function setBy(v: string) {
    if (v === 'none') onchange(null);
    else if (cutout) onchange({ ...cutout, by: v });
    else onchange(newCutout(v as 'person', v === 'person' ? { kind: 'blur', amount: 0.5 } : { kind: 'nothing' }));
  }

  async function setBehind(kind: Behind['kind']) {
    if (!cutout) return;
    const of = $state.snapshot(cutout) as Cutout;
    if (kind === 'blur') onchange({ ...of, behind: { kind, amount: 0.5 } });
    else if (kind === 'color') onchange({ ...of, behind: { kind, color: [0.1, 0.11, 0.14, 1] } });
    else if (kind === 'nothing') onchange({ ...of, behind: { kind } });
    else {
      const file = await onfile();
      if (file) onchange({ ...of, behind: { kind: 'picture', file } });
    }
  }

  /** The middle of the few points around a click: one alone can be noise. */
  function pick(e: MouseEvent) {
    const img = e.currentTarget as HTMLImageElement;
    const r = img.getBoundingClientRect();
    const cv = document.createElement('canvas');
    cv.width = cv.height = 7;
    const g = cv.getContext('2d', { willReadFrequently: true });
    if (!g || !cutout || r.width <= 0) return;
    const x = ((e.clientX - r.left) / r.width) * img.naturalWidth;
    const y = ((e.clientY - r.top) / r.height) * img.naturalHeight;
    g.drawImage(img, x - 3.5, y - 3.5, 7, 7, 0, 0, 7, 7);
    const d = g.getImageData(0, 0, 7, 7).data;
    const middle = (c: number) => {
      const v = Array.from({ length: 49 }, (_, i) => i * 4).filter((i) => d[i + 3] > 0).map((i) => d[i + c]).sort((a, b) => a - b);
      return (v[v.length >> 1] ?? 0) / 255;
    };
    onchange({ ...cutout, color: [middle(0), middle(1), middle(2), 1] });
  }
</script>

<div class="group">
  <div class="grow">
    <span class="glabel">Take out</span>
    <span class="gcontrol">
      <select aria-label="Take out" value={known ? by : 'other'} onchange={(e) => setBy(e.currentTarget.value)}>
        <option value="none">Nothing</option>
        <option value="person" disabled={!people}>What Is Behind the Person</option>
        <option value="color">A Coloured Wall</option>
        {#if !known}<option value="other" disabled>From a Newer Version</option>{/if}
      </select>
    </span>
  </div>
  {#if cutout && by === 'color'}
    <div class="grow stack">
      <span class="glabel">Colour of the wall</span>
      <span class="wall">
        <input type="color" aria-label="Colour of the wall" value={rgbaToHex(cutout.color)} oninput={(e) => onchange({ ...cutout, color: hexToRgba(e.currentTarget.value) }, 'cutout-color')} />
        <span class="caption muted">{picture ? 'Or click the wall in the picture.' : ''}</span>
      </span>
      {#if picture}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
        <img class="pick" src={picture} alt="As it was recorded" crossorigin="anonymous" draggable="false" onclick={pick} />
      {/if}
    </div>
    <SliderRow label="How much goes" value={cutout.reach} reset={0.25} oninput={(reach) => onchange({ ...cutout, reach }, 'cutout-reach')} />
    <SliderRow label="Soft edges" value={cutout.soft} reset={0.15} oninput={(soft) => onchange({ ...cutout, soft }, 'cutout-soft')} />
  {/if}
  {#if cutout && known}
    <div class="grow stack">
      <span class="glabel">Behind</span>
      <span class="segmented" role="radiogroup" aria-label="Behind">
        {#each [['nothing', 'Nothing'], ['blur', 'Blur'], ['color', 'Colour'], ['picture', 'Picture…']] as [k, label] (k)}
          <button role="radio" aria-checked={behind.kind === k} onclick={() => void setBehind(k as Behind['kind'])}>{label}</button>
        {/each}
      </span>
      {#if behind.kind === 'nothing'}<span class="caption">{under} shows there.</span>{/if}
    </div>
    {#if behind.kind === 'blur'}
      <SliderRow label="Blur" value={behind.amount} reset={0.5} oninput={(amount) => onchange({ ...cutout, behind: { kind: 'blur', amount } }, 'cutout-blur')} />
    {:else if behind.kind === 'color'}
      <div class="grow">
        <span class="glabel">Colour</span>
        <span class="gcontrol">
          <input type="color" aria-label="Colour behind" value={rgbaToHex(behind.color)} oninput={(e) => onchange({ ...cutout, behind: { kind: 'color', color: hexToRgba(e.currentTarget.value) } }, 'cutout-behind')} />
        </span>
      </div>
    {/if}
  {/if}
</div>
{#if !people}
  <p class="caption muted note">Finding people works on a Mac, iPhone or iPad. In front of a wall of one colour, this works everywhere.</p>
{/if}
{#if onall && cutout}
  <div class="actions"><button onclick={onall}>Use on All Clips</button></div>
{/if}

<style>
  .wall {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .pick {
    align-self: center;
    max-width: 100%;
    max-height: 170px;
    border-radius: 6px;
    cursor: crosshair;
  }
  .note {
    padding: 0 4px;
  }
  .actions {
    display: flex;
    gap: 6px;
  }
</style>
