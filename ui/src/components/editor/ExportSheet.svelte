<script lang="ts">
  import { errorText } from '../../lib/api.ts';
  import { editor, formatTime, type Cover } from '../../lib/editor.ts';
  import { formatBytes, scUrl } from '../../lib/format.ts';
  import {
    AUDIO_LABELS,
    FORMAT_ALLOWED,
    GIF_FPS,
    isAnimation,
    VIDEO_FPS,
    VIDEO_LABELS,
    forFormat,
    forPlace,
    sizeOptions,
    type FrameShape,
    type ExportEstimate,
    type ExportOptions,
    type ExportSettings,
    type Format,
    type Place,
  } from '../../lib/exporting.ts';
  import Modal from '../Modal.svelte';

  let {
    onclose,
    onstarted,
    frame = 'original',
    onframe,
    range = null,
    cover = null,
    oncover,
    onasset,
    revision = 0,
    playhead = 0,
  }: {
    onclose: () => void;
    /** `separate`: it makes a folder of files. */
    onstarted: (job: string, separate: boolean) => void;
    frame?: FrameShape;
    onframe?: (shape: FrameShape) => Promise<void>;
    /** The part of the timeline selected with I and O. */
    range?: [number, number] | null;
    /** The picture that stands for the video; without one the app chooses. */
    cover?: Cover | null;
    oncover: (cover: Cover | null) => Promise<void>;
    /** Asks for a picture and copies it into the project. */
    onasset: () => Promise<string | null>;
    revision?: number;
    playhead?: number;
  } = $props();

  const coverName = $derived(cover?.file ? 'A picture you chose' : cover?.at_tl_ns != null ? `The frame at ${formatTime(cover.at_tl_ns)}` : 'Chosen by the app');

  async function coverPicture() {
    const file = await onasset();
    if (file) await oncover({ file });
  }

  let opts = $state<ExportOptions | null>(null);
  let st = $state<ExportSettings>(forFormat('mp4'));
  let est = $state<ExportEstimate | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let onlyPart = $state(false);
  const part = $derived(onlyPart && range ? range : null);
  let presetName = $state('');
  let customW = $state(0);
  let customH = $state(0);

  const FRAMES: FrameShape[] = ['original', '16:9', '4:3', '1:1', '4:5', '9:16'];
  const nameOf = (f: FrameShape) => (f === 'original' ? 'original shape' : f);
  /** A shape this export has and the project hasn't. */
  const ownFrame = $derived(st.frame && st.frame !== frame && !st.separate ? st.frame : null);
  const ratio = $derived.by(() => {
    if (ownFrame && ownFrame !== 'original') {
      const [w, h] = ownFrame.split(':').map(Number);
      return w / h;
    }
    return opts ? opts.ratio[0] / opts.ratio[1] : 16 / 9;
  });
  const place = $derived(opts?.places.find((p) => p.id === st.made_for));
  let reshaping = $state(false);

  function usePlace(p: Place) {
    st = forPlace(p, st);
  }

  async function switchFrame(shape: FrameShape) {
    if (!onframe) return;
    reshaping = true;
    try {
      await onframe(shape);
      opts = (await editor.exportOptions()) as ExportOptions;
      st = { ...st };
    } catch (e) {
      error = errorText(e);
    } finally {
      reshaping = false;
    }
  }
  const isGif = $derived(st.format === 'gif');
  const isAnim = $derived(isAnimation(st.format));
  const allowed = $derived(FORMAT_ALLOWED[st.format]);
  const fpsList = $derived(isAnim ? GIF_FPS : VIDEO_FPS);
  const sizeKey = $derived(st.size.kind === 'class' ? `class:${st.size.value}` : st.size.kind === 'original' ? 'original' : st.size.kind === 'long' ? `long:${st.size.value}` : 'custom');

  function avail(v: string, enc: 'best' | 'fast'): boolean {
    if (!opts) return true;
    if (v === 'gif') return true;
    return opts.available.video[v]?.[enc] ?? false;
  }

  async function load() {
    try {
      opts = (await editor.exportOptions()) as ExportOptions;
      const f = opts.store.last_format ?? 'mp4';
      st = opts.store.per_format[f] ? { ...forFormat(f), ...opts.store.per_format[f] } : forFormat(f);
    } catch (e) {
      error = errorText(e);
    }
  }

  $effect(() => {
    void load();
  });

  $effect(() => {
    if (opts && !opts.available.gifski && st.gif.mode === 'gifski') st.gif.mode = 'palette';
  });

  $effect(() => {
    if (opts && st.encoder === 'best' && !avail(st.video, 'best') && avail(st.video, 'fast')) st.encoder = 'fast';
  });

  $effect(() => {
    const snap = $state.snapshot(st);
    const wanted = part;
    let stale = false;
    const timer = setTimeout(async () => {
      try {
        const next = (await editor.exportEstimate(snap, wanted)) as ExportEstimate;
        if (stale) return;
        est = next;
        error = null;
        if (st.size.kind !== 'width' && st.size.kind !== 'height') {
          customW = est.canvas.w;
          customH = est.canvas.h;
        }
      } catch (e) {
        if (stale) return;
        est = null;
        error = errorText(e);
      }
    }, 120);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  function setFormat(f: Format) {
    const saved = opts?.store.per_format[f];
    st = saved ? { ...forFormat(f), ...saved } : forFormat(f);
  }

  function setSize(key: string) {
    if (key === 'original') st.size = { kind: 'original' };
    else if (key.startsWith('class:')) st.size = { kind: 'class', value: Number(key.slice(6)) };
    else if (key.startsWith('long:')) st.size = { kind: 'long', value: Number(key.slice(5)) };
    else st.size = { kind: 'width', value: customW || est?.canvas.w || 1280 };
  }

  function typedW(w: number) {
    customW = w;
    customH = Math.round(w / ratio);
    st.size = { kind: 'width', value: w };
  }

  function typedH(h: number) {
    customH = h;
    customW = Math.round(h * ratio);
    st.size = { kind: 'height', value: h };
  }

  async function attempt(f: () => Promise<void>) {
    try {
      await f();
    } catch (e) {
      error = errorText(e);
    }
  }

  const chooseFolder = () =>
    attempt(async () => {
      const p = await editor.chooseFolder();
      if (p) st.out_dir = p;
    });

  const savePreset = () =>
    attempt(async () => {
      if (!presetName.trim()) return;
      opts = { ...opts!, store: (await editor.exportPresetSave(presetName.trim(), $state.snapshot(st))) as ExportOptions['store'] };
      presetName = '';
    });

  function usePreset(name: string) {
    const p = opts?.store.presets.find((x) => x.name === name);
    if (p) st = { ...forFormat(p.settings.format), ...$state.snapshot(p.settings) };
  }

  const deletePreset = (name: string) =>
    attempt(async () => {
      opts = { ...opts!, store: (await editor.exportPresetDelete(name)) as ExportOptions['store'] };
    });

  async function start() {
    busy = true;
    try {
      const job = await editor.exportStart($state.snapshot(st), part);
      onstarted(job, !!st.separate && !isAnim);
      onclose();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function seconds(s: number): string {
    if (s < 60) return `${Math.max(1, Math.round(s))} s`;
    return `${Math.round(s / 60)} min`;
  }

  const sizes = $derived(sizeOptions(isAnim, ownFrame ? null : (opts?.reference ?? null), st.size));
</script>

<Modal kind="hanging" label="Export" width={520} {onclose}>
  <header>
    <h1>Export</h1>
    {#if opts?.store.presets.length}
      <select aria-label="Presets" value="" onchange={(e) => usePreset(e.currentTarget.value)}>
        <option value="" disabled>Presets</option>
        {#each opts.store.presets as p (p.name)}<option value={p.name}>{p.name}</option>{/each}
      </select>
    {/if}
  </header>

  <div class="body">
    <div class="dests" role="radiogroup" aria-label="Made for">
      {#each opts?.places ?? [] as p (p.id)}
        <button role="radio" class="chip" aria-checked={place?.id === p.id} title={p.hint} onclick={() => usePlace(p)}>{p.name}</button>
      {/each}
    </div>
    {#if place}
      <p class="caption hint">{place.hint}</p>
    {/if}
    {#if opts?.newer}
      <p class="frame-note" role="status"><span>{opts.newer}</span></p>
    {/if}
    {#if ownFrame}
      <p class="frame-note plain-note" role="status">
        <span>This export is {nameOf(ownFrame)}. Your project stays {nameOf(frame)}.</span>
        {#if onframe}<button class="plain" disabled={reshaping} title="Change the project's frame, to arrange the screen, camera and text for it" onclick={() => switchFrame(ownFrame)}>Change the Project Too</button>{/if}
      </p>
    {/if}
    {#each est?.notes ?? [] as n (n)}
      <p class="frame-note" role="status"><span>{n}</span></p>
    {/each}

    <div class="segmented formats" role="radiogroup" aria-label="Format">
      {#each [['mp4', 'MP4'], ['mov', 'MOV'], ['webm', 'WebM'], ['gif', 'GIF'], ['webp', 'WebP']] as [f, label] (f)}
        <button
          role="radio"
          aria-checked={st.format === f}
          disabled={f === 'webp' && !avail(f, 'best')}
          title={f === 'webp' ? 'Animated WebP: smaller than GIF, full colour' : undefined}
          onclick={() => setFormat(f as Format)}>{label}</button>
      {/each}
    </div>

    <div class="group">
      {#if !isAnim}
        <div class="grow">
          <span class="glabel">Video</span>
          <span class="gcontrol">
            <select value={st.video} onchange={(e) => (st.video = e.currentTarget.value as ExportSettings['video'])} aria-label="Video codec">
              {#each allowed.video as v (v)}<option value={v} disabled={!avail(v, 'best') && !avail(v, 'fast')}>{VIDEO_LABELS[v]}</option>{/each}
            </select>
          </span>
        </div>
        <div class="grow">
          <span class="glabel">Audio</span>
          <span class="gcontrol">
            <select value={st.audio} onchange={(e) => (st.audio = e.currentTarget.value as ExportSettings['audio'])} aria-label="Audio codec">
              {#each allowed.audio as a (a)}<option value={a}>{AUDIO_LABELS[a]}</option>{/each}
            </select>
          </span>
        </div>
        <div class="grow">
          <span class="glabel">Encoder</span>
          <span class="gcontrol">
            <span class="segmented" role="radiogroup" aria-label="Encoder">
              <button role="radio" aria-checked={st.encoder === 'best'} disabled={!avail(st.video, 'best')} onclick={() => (st.encoder = 'best')}>Best Quality</button>
              <button role="radio" aria-checked={st.encoder === 'fast'} disabled={!avail(st.video, 'fast')} title={avail(st.video, 'fast') ? 'Hardware encoder' : 'No hardware encoder for this codec here'} onclick={() => (st.encoder = 'fast')}>Fast</button>
            </span>
          </span>
        </div>
        <div class="grow">
          <span class="glabel">Quality</span>
          <span class="gcontrol">
            <select
              aria-label="Quality"
              value={st.quality.tier}
              onchange={(e) => {
                const q = e.currentTarget.value;
                st.quality = q === 'custom' ? { tier: 'custom', crf: 23, kbps: null } : q === 'target_size' ? { tier: 'target_size', mb: 25 } : { tier: q as 'small' };
              }}
            >
              {#each [['small', 'Small'], ['balanced', 'Balanced'], ['high', 'High'], ['target_size', 'Size Limit'], ['custom', 'Custom']] as [q, label] (q)}
                <option value={q}>{label}</option>
              {/each}
            </select>
          </span>
        </div>
        {#if st.quality.tier === 'target_size'}
          <div class="grow">
            <span class="glabel">Largest file</span>
            <span class="gcontrol">
              <input
                type="number"
                min="1"
                max="100000"
                step="1"
                value={st.quality.mb}
                oninput={(e) => (st.quality = { tier: 'target_size', mb: Math.max(0.5, Number(e.currentTarget.value) || 25) })}
                aria-label="Largest file in megabytes"
              /> MB
              <span class="caption">smaller sizes lower the picture size</span>
            </span>
          </div>
        {/if}
        {#if st.quality.tier === 'custom'}
          {const q = $derived(st.quality)}
          <div class="grow">
            <span class="glabel">{q.kbps != null ? 'Bitrate' : 'Constant quality'}</span>
            <span class="gcontrol">
              {#if q.kbps != null}
                <input type="number" min="200" max="200000" step="100" value={q.kbps} oninput={(e) => (st.quality = { tier: 'custom', crf: null, kbps: Number(e.currentTarget.value) })} aria-label="Kilobits per second" /> kbps
              {:else}
                <input type="range" min="10" max="50" step="1" value={q.crf ?? 23} oninput={(e) => (st.quality = { tier: 'custom', crf: Number(e.currentTarget.value), kbps: null })} aria-label="CRF" />
                <span class="num tnum">CRF {q.crf}</span>
              {/if}
              <button class="plain" onclick={() => (st.quality = q.kbps != null ? { tier: 'custom', crf: 23, kbps: null } : { tier: 'custom', crf: null, kbps: 8000 })}>{q.kbps != null ? 'Use CRF' : 'Use Bitrate'}</button>
            </span>
          </div>
        {/if}
      {:else}
        {#if st.format === 'webp'}
          <div class="grow">
            <span class="glabel">Quality</span>
            <span class="gcontrol">
              <select aria-label="Quality" value={st.quality.tier} onchange={(e) => (st.quality = { tier: e.currentTarget.value as 'small' })}>
                {#each [['small', 'Small'], ['balanced', 'Balanced'], ['high', 'High']] as [q, label] (q)}
                  <option value={q}>{label}</option>
                {/each}
              </select>
            </span>
          </div>
        {/if}
        {#if isGif}
        <div class="grow">
          <span class="glabel">Encoder</span>
          <span class="gcontrol">
            <span class="segmented" role="radiogroup" aria-label="GIF encoder">
              <button role="radio" aria-checked={st.gif.mode === 'gifski'} disabled={opts ? !opts.available.gifski : false} onclick={() => (st.gif.mode = 'gifski')}>Best Quality (gifski)</button>
              <button role="radio" aria-checked={st.gif.mode === 'palette'} onclick={() => (st.gif.mode = 'palette')}>Palette</button>
            </span>
          </span>
        </div>
        {#if st.gif.mode === 'gifski'}
          {#each [['quality', 'Quality'], ['motion_quality', 'Motion quality'], ['lossy', 'Lossy quality']] as [k, label] (k)}
            <div class="grow">
              <span class="glabel">{label}</span>
              <span class="gcontrol">
                <input type="range" min="1" max="100" step="1" value={st.gif[k as 'quality']} oninput={(e) => (st.gif[k as 'quality'] = Number(e.currentTarget.value))} aria-label={label} />
                <span class="num tnum">{st.gif[k as 'quality']}</span>
              </span>
            </div>
          {/each}
        {:else}
          <div class="grow">
            <span class="glabel">Colours</span>
            <span class="gcontrol">
              <select value={st.gif.colors} onchange={(e) => (st.gif.colors = Number(e.currentTarget.value))} aria-label="Colours">
                {#each [32, 64, 128, 256] as c (c)}<option value={c}>{c}</option>{/each}
              </select>
              <label class="inline"><input type="checkbox" class="switch" bind:checked={st.gif.dither} /> Dither</label>
            </span>
          </div>
        {/if}
        {/if}
        <div class="grow">
          <span class="glabel">Loop</span>
          <span class="gcontrol">
            <select
              value={st.gif.repeat.kind}
              onchange={(e) => {
                const k = e.currentTarget.value;
                st.gif.repeat = k === 'times' ? { kind: 'times', times: 3 } : { kind: k as 'forever' };
              }}
              aria-label="Loop"
            >
              <option value="forever">Forever</option>
              <option value="once">Play once</option>
              <option value="times">Several times</option>
            </select>
            {#if st.gif.repeat.kind === 'times'}
              <input type="number" min="2" max="100" value={st.gif.repeat.times} oninput={(e) => (st.gif.repeat = { kind: 'times', times: Number(e.currentTarget.value) })} aria-label="Times" />
            {/if}
          </span>
        </div>
      {/if}
      <div class="grow">
        <span class="glabel">Frame rate</span>
        <span class="gcontrol">
          <select value={st.fps} onchange={(e) => (st.fps = Number(e.currentTarget.value))} aria-label="Frame rate">
            {#each fpsList as f (f)}<option value={f} disabled={!!opts && f > opts.recording_fps + 0.1}>{f} fps{isGif && f === 30 ? ' (about)' : ''}</option>{/each}
          </select>
        </span>
      </div>
      {#if !st.separate}
        <div class="grow">
          <span class="glabel">Frame</span>
          <span class="gcontrol">
            <select value={ownFrame ?? ''} onchange={(e) => (st.frame = (e.currentTarget.value || null) as FrameShape | null)} aria-label="Frame">
              <option value="">As in the Project ({nameOf(frame)})</option>
              {#each FRAMES.filter((f) => f !== frame) as f (f)}<option value={f}>{f === 'original' ? 'Original' : f}</option>{/each}
            </select>
          </span>
        </div>
      {/if}
      <div class="grow">
        <span class="glabel">Size</span>
        <span class="gcontrol">
          <select value={sizeKey} onchange={(e) => setSize(e.currentTarget.value)} aria-label="Size">
            {#each sizes as [k, label] (k)}<option value={k}>{label}</option>{/each}
          </select>
        </span>
      </div>
      {#if sizeKey === 'custom'}
        <div class="grow">
          <span class="glabel">Width × height</span>
          <span class="gcontrol">
            <input type="number" min="16" max="8192" value={customW} oninput={(e) => typedW(Number(e.currentTarget.value))} aria-label="Width" />
            <span>×</span>
            <input type="number" min="16" max="8192" value={customH} oninput={(e) => typedH(Number(e.currentTarget.value))} aria-label="Height" />
          </span>
        </div>
        <label class="grow">
          <span class="glabel">Allow upscaling</span>
          <input type="checkbox" class="switch" bind:checked={st.upscale} />
        </label>
      {/if}
    </div>

    {#if !isAnim && !st.separate}
      <div class="group">
        <div class="grow">
          <img class="cover" src="{scUrl('cover')}/{revision}.png" alt="Cover" />
          <span class="glabel">
            Cover
            <span class="caption muted">{coverName}</span>
          </span>
          <span class="gcontrol">
            <button onclick={() => void oncover({ at_tl_ns: Math.round(playhead) })} title="Uses the frame at {formatTime(playhead)}">Frame at Playhead</button>
            <button onclick={() => void coverPicture()}>Picture…</button>
            {#if cover}<button class="plain" onclick={() => void oncover(null)}>Reset</button>{/if}
          </span>
        </div>
        {#if cover}
          <div class="grow">
            <label class="glabel" for="cover-file">Also save the cover as a picture</label>
            <span class="gcontrol"><input id="cover-file" type="checkbox" class="switch" checked={!!st.cover_file} onchange={(e) => (st.cover_file = e.currentTarget.checked)} /></span>
          </div>
        {/if}
      </div>
    {/if}

    <div class="group">
      <div class="grow">
        <span class="glabel">Export</span>
        <span class="gcontrol">
          <span class="segmented" role="radiogroup" aria-label="How much to export">
            <button role="radio" aria-checked={!part} onclick={() => (onlyPart = false)}>Whole Video</button>
            <button role="radio" aria-checked={!!part} disabled={!range} title={range ? undefined : 'Mark a part on the timeline with I and O first'} onclick={() => (onlyPart = true)}
              >{range ? `${formatTime(range[0])} to ${formatTime(range[1])}` : 'Selected Part'}</button>
          </span>
        </span>
      </div>
      {#if !isAnim}
        <div class="grow">
          <span class="glabel">Files</span>
          <span class="gcontrol">
            <span class="segmented" role="radiogroup" aria-label="Files">
              <button role="radio" aria-checked={!st.separate} onclick={() => (st.separate = false)}>One Video</button>
              <button role="radio" aria-checked={!!st.separate} title="A folder with the screen, the camera and each sound on its own, for another editor" onclick={() => (st.separate = true)}>Separate Files</button>
            </span>
          </span>
        </div>
      {/if}
      <div class="grow">
        <span class="glabel">Save to</span>
        <span class="gcontrol path">
          <span class="ell muted">{st.out_dir ?? opts?.default_dir ?? 'Next to the recording'}</span>
          <button onclick={chooseFolder}>Choose…</button>
        </span>
      </div>
      <div class="grow">
        <span class="glabel">Name</span>
        <span class="gcontrol"><input type="text" bind:value={st.name} aria-label="File name" spellcheck="false" /></span>
      </div>
      <div class="grow">
        <span class="caption muted">Name tokens: {'{title} {date} {time} {size} {fps} {format}'}</span>
      </div>
    </div>

    <div class="estimate" aria-live="polite">
      {#if est}
        <span class="tnum">{est.canvas.w} × {est.canvas.h} · {formatTime(est.duration_ns)} · {est.fps} fps · about {formatBytes(est.bytes_low)}–{formatBytes(est.bytes_high)} · about {seconds(est.seconds)}</span>
        <span class="caption ell">{est.file}</span>
        {#if est.files?.length}
          <span class="caption">{est.files.join(' · ')}</span>
          <span class="caption muted">All start together and have the same length. Text, pictures, transitions and fades are only in the one video.</span>
        {/if}
        {#if est.less_compatible}<span class="warn small">{est.less_compatible}</span>{/if}
        {#if est.too_large_for_fast}<span class="warn small">The hardware H.264 encoder stops at 4096 pixels; choose a smaller size, HEVC, or Best Quality.</span>{/if}
      {/if}
      {#if error}<span class="warn small">{error}</span>{/if}
    </div>
  </div>

  <footer>
    <span class="preset">
      <input type="text" placeholder="Preset name" bind:value={presetName} aria-label="Preset name" />
      <button onclick={savePreset} disabled={!presetName.trim()}>Save Preset</button>
      {#if opts?.store.presets.length}
        <select aria-label="Delete a preset" value="" onchange={(e) => deletePreset(e.currentTarget.value)}>
          <option value="" disabled>Delete…</option>
          {#each opts.store.presets as p (p.name)}<option value={p.name}>{p.name}</option>{/each}
        </select>
      {/if}
    </span>
    <span class="spacer"></span>
    <button onclick={onclose}>Cancel</button>
    <button class="primary" onclick={start} disabled={busy || !est || est.too_large_for_fast}>Export</button>
  </footer>
</Modal>

<style>
  .cover {
    flex: none;
    max-width: 72px;
    height: 48px;
    object-fit: contain;
    border-radius: 4px;
    background: var(--fill);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 16px 6px;
  }
  .body {
    overflow-y: auto;
    padding: 6px 16px 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .formats {
    display: flex;
  }
  .gcontrol input[type='number'] {
    width: 72px;
  }
  .gcontrol input[type='text'] {
    width: 220px;
  }
  .gcontrol input[type='range'] {
    width: 130px;
  }
  .num {
    min-width: 50px;
    color: var(--label-2);
    font-size: 11px;
  }
  .inline {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .path {
    max-width: 70%;
  }
  .ell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .estimate {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 0 4px;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 16px 14px;
    border-top: 1px solid var(--separator);
  }
  .preset {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .preset input {
    width: 110px;
  }
  .spacer {
    flex: 1;
  }
  .dests {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip {
    border-radius: 999px;
    padding: 3px 11px;
    font-size: 12px;
  }
  .chip[aria-checked='true'] {
    background: var(--accent);
    border-color: transparent;
    color: #fff;
  }
  .hint {
    margin: -4px 2px 0;
  }
  .frame-note {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 6px 10px;
    border-radius: 8px;
    font-size: 12px;
    background: color-mix(in srgb, var(--orange, #ff9f0a) 16%, transparent);
  }
  .plain-note {
    background: color-mix(in srgb, var(--label-1, currentColor) 8%, transparent);
  }
  .frame-note span {
    flex: 1;
  }
</style>
