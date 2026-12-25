<script lang="ts">
  import { api, errorText } from '../../lib/api.ts';
  import {
    COPY_HERE,
    ENTER_CODE,
    KEEP_SHARING,
    PHONE_ENTER_CODE,
    SEND_CODE,
    YOUR_DEVICES,
    shareAt,
    LOCAL_NETWORK_DENIED,
    PAIR_DEVICE,
    SHARE_SWITCH,
    REMOTE_SWITCH,
    PAUSED,
    OLD_PAIRING,
    SEND_VIDEO,
    ALREADY_ON_MAC,
    countdown,
    deviceKind,
    etaText,
    servedText,
    folderName,
    isListing,
    linkApi,
    listingErrorText,
    linkPosterUrl,
    pairErrorText,
    resultText,
    whenLabel,
    type LibraryItem,
    type LinkExport,
    type LinkListing,
    type LinkProgress,
    type LinkProject,
    type LinkResult,
    type LinkServedProgress,
    type LinkState,
    otherCopyText,
  } from '../../lib/appinfo.ts';
  import { onEvent } from '../../lib/events.ts';
  import { formatBytes, formatElapsed, revealLabel } from '../../lib/format.ts';
  import { isObject } from '../../lib/guards.ts';
  import Icon from '../Icon.svelte';

  let {
    send = null,
    notice = null,
    onclose,
  }: { send?: LibraryItem | null; notice?: string | null; onclose: () => void } = $props();

  let st = $state<LinkState>({ available: true, browse: 'starting' });
  let progress = $state<LinkProgress | null>(null);
  /** Bytes and pace of what other devices copy with this Mac, by id (ADR-091). */
  let servedProgress = $state<Record<string, LinkServedProgress>>({});
  let device = $state<string | null>(null);
  let projects = $state<LinkListing<LinkProject> | null>(null);
  let videos = $state<LinkListing<LinkExport> | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let saved = $state<string | null>(null);
  let savedFrom = $state<string | null>(null);
  let pairAt = $state(0);
  let now = $state(Date.now());
  let entering = $state(false);
  let typed = $state('');
  let lastResult = '';

  const devices = $derived(st.devices ?? []);
  const current = $derived(devices.find((d) => d.id === device) ?? null);
  const online = $derived(!!current?.online);
  const kind = $derived(deviceKind(current?.model, current?.role));
  const sharing = $derived(st.sharing ?? { on: false, active: false });
  const transfer = $derived(st.transfer ?? null);
  const served = $derived(sharing.transfers ?? []);
  const result = $derived(st.result ?? null);
  const left = $derived(st.pairing ? st.pairing.expires_s - (now - pairAt) / 1000 : 0);
  const said = $derived(result ? resultText(result, devices) : null);

  $effect(() => {
    if (notice) error = notice;
  });

  $effect(() => {
    const offs = [
      onEvent('link-changed', isObject, (v) => apply(v as unknown as LinkState)),
      onEvent('link-progress', isObject, (v) => (progress = v as unknown as LinkProgress)),
      onEvent('link-serve-progress', isObject, (v) => {
        const p = v as unknown as LinkServedProgress;
        servedProgress = { ...servedProgress, [p.id]: p };
      }),
    ];
    linkApi
      .open()
      .then(apply)
      .catch((e) => (error = errorText(e)));
    const tick = setInterval(() => (now = Date.now()), 1000);
    return () => {
      offs.forEach((off) => off());
      clearInterval(tick);
      linkApi.close().catch(() => {});
    };
  });

  function apply(next: LinkState) {
    if (next.pairing && !st.pairing) {
      pairAt = Date.now();
      now = pairAt;
    }
    st = next;
    if (!next.transfer) progress = null;
    const live = new Set((next.sharing?.transfers ?? []).map((t) => t.id));
    if (Object.keys(servedProgress).some((id) => !live.has(id))) {
      servedProgress = Object.fromEntries(Object.entries(servedProgress).filter(([id]) => live.has(id)));
    }
    if (!device || !(next.devices ?? []).some((d) => d.id === device)) {
      device = (next.devices ?? []).find((d) => d.online)?.id ?? next.devices?.[0]?.id ?? null;
    }
    const r = next.result;
    const key = r ? JSON.stringify(r) : '';
    if (key === lastResult) return;
    lastResult = key;
    if (r?.op === 'pull' && r.ok && device) loadProjects(device);
    if (next.pairing) {
      entering = false;
      typed = '';
    }
  }

  async function enterCode(e: Event) {
    e.preventDefault();
    if (!typed.trim()) return;
    await run(() => linkApi.pairEnter(typed.trim()));
  }

  $effect(() => {
    const d = device;
    const near = online;
    projects = null;
    videos = null;
    if (d && near) {
      loadProjects(d);
      loadVideos(d);
    }
  });

  async function loadProjects(d: string) {
    loading = true;
    try {
      const l = await linkApi.projects(d);
      if (isListing<LinkProject>(l) && d === device) projects = l;
    } catch (e) {
      error = errorText(e);
    } finally {
      loading = false;
    }
  }

  async function loadVideos(d: string) {
    try {
      const l = await linkApi.exports(d);
      if (isListing<LinkExport>(l) && d === device) videos = l;
    } catch (e) {
      error = errorText(e);
    }
  }

  async function run(f: () => Promise<unknown>) {
    error = null;
    saved = null;
    try {
      await f();
    } catch (e) {
      error = errorText(e);
    }
  }

  function retry(r: LinkResult) {
    if (!device) return;
    const d = device;
    if (r.op === 'pull') {
      const p = projects?.items.find((i) => i.title === r.title);
      if (p) run(() => linkApi.pull(d, p.id));
    } else if (r.op === 'pull_export') {
      const v = videos?.items.find((i) => i.name === r.title);
      if (v) run(() => linkApi.pullExport(d, v.id));
    } else if (send && r.kind === 'project') {
      run(() => linkApi.pushProject(d, folderName(send!.dir)));
    }
  }

  const savable = (r: LinkResult) => r.ok && !!r.path && (r.op === 'pull_export' || (r.op === 'receive' && r.kind === 'export'));

  async function saveVideo(r: LinkResult) {
    if (!r.path) return;
    await run(async () => {
      const to = await linkApi.saveExport(r.path!);
      if (to) {
        saved = to.path;
        savedFrom = r.path!;
      }
    });
  }

  const busy = $derived(!!transfer);
  const pct = $derived(progress && progress.total_bytes > 0 ? Math.round((100 * progress.done_bytes) / progress.total_bytes) : 0);
  const eta = $derived(progress ? etaText(progress.done_bytes, progress.total_bytes, progress.bps) : null);

  function servedPct(done: number | undefined, total: number | undefined): number {
    return done !== undefined && total ? Math.round((100 * done) / total) : 0;
  }
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-labelledby="link-h">
  <header>
    <h2 id="link-h"><Icon name="devices" size={15} />{YOUR_DEVICES}</h2>
    <span class="spacer"></span>
    <button onclick={onclose}>Done</button>
  </header>

  {#if error}<p class="warn" role="alert"><Icon name="warning" size={14} /><span>{error}</span></p>{/if}

  {#if st.browse === 'denied'}
    <div class="state" role="alert">
      <Icon name="lock" size={22} />
      <p>simple-capture can’t look for your other devices.</p>
      <p class="caption">{LOCAL_NETWORK_DENIED}</p>
    </div>
  {:else if st.browse === 'failed'}
    <div class="state" role="alert">
      <Icon name="warning" size={22} />
      <p>The local network can’t be searched right now.</p>
      <p class="caption">Check that Wi-Fi is on, then close this sheet and open it again.</p>
    </div>
  {:else if st.pairing?.mode === 'enter'}
    <div class="state" aria-live="polite">
      <Icon name="link" size={22} />
      <p>Waiting for {st.pairing.name || 'the other device'}…</p>
      <p class="caption">Keep simple-capture open on it, showing the code, on the same Wi-Fi as this Mac.</p>
      <p class="caption tnum">{left > 0 ? `This works for ${countdown(left)}.` : 'The code has expired.'}</p>
      <div class="row center"><button onclick={() => run(() => linkApi.pairCancel())}>Cancel</button></div>
    </div>
  {:else if st.pairing}
    <div class="state" aria-live="polite">
      <Icon name="link" size={22} />
      {#if st.pairing.code}<p class="code tnum sel" aria-label="Pairing code {st.pairing.code.split('').join(' ')}">{st.pairing.code}</p>{/if}
      <p>On the other device, choose Enter a Code and type or paste this code.</p>
      <p class="caption">On an iPhone or iPad: simple-capture → {PHONE_ENTER_CODE} (or the Library’s Your Devices button). On another Mac: {YOUR_DEVICES} → {ENTER_CODE.replace('…', '')}. Both need to be on the same Wi-Fi.</p>
      <p class="caption tnum">{left > 0 ? `The code works once, for ${countdown(left)}.` : 'The code has expired.'}</p>
      <div class="row center">
        <button onclick={() => run(() => linkApi.pairCancel())}>Cancel</button>
        {#if left > 0}<button onclick={(e) => { const at = shareAt(e); run(() => linkApi.shareCode(at)); }}>{SEND_CODE}</button>{/if}
        {#if left <= 0}<button class="primary" onclick={() => run(() => linkApi.pairBegin())}>Show a New Code</button>{/if}
      </div>
    </div>
  {:else if entering}
    <form class="state" onsubmit={enterCode}>
      <Icon name="link" size={22} />
      <label for="link-code">Type or paste the code the other device shows.</label>
      <input id="link-code" class="code-input tnum" bind:value={typed} autocomplete="off" spellcheck="false" placeholder="XXXXX-XXXXX" maxlength="600" />
      {#if pairErrorText(st.pair_error)}<p class="caption bad" role="alert">{pairErrorText(st.pair_error)}</p>{/if}
      <p class="caption">On the other device, choose {PAIR_DEVICE.replace('…', '')}. A code sent with AirDrop opens here by itself. Both need to be on the same Wi-Fi.</p>
      <div class="row center">
        <button type="button" onclick={() => (entering = false)}>Cancel</button>
        <button type="submit" class="primary" disabled={!typed.trim()}>Pair</button>
      </div>
    </form>
  {:else}
    <div class="body">
      <aside aria-label="Your devices">
        <h3>{YOUR_DEVICES}</h3>
        {#if st.browse === 'starting' && !devices.length}
          <p class="caption muted">Looking for your devices…</p>
        {/if}
        <ul class="devices">
          {#each devices as d (d.id)}
            <li class={{ on: d.id === device }}>
              <button class="device" aria-pressed={d.id === device} onclick={() => (device = d.id)}>
                <Icon name={deviceKind(d.model, d.role) === 'Mac' ? 'display' : 'phone'} size={14} />
                <span class="dname">{d.name}</span>
                <span class={['dot', { online: d.online }]} title={d.online ? 'Nearby' : 'Not nearby'}></span>
              </button>
            </li>
          {/each}
        </ul>
        {#if pairErrorText(st.pair_error)}<p class="caption bad" role="alert">{pairErrorText(st.pair_error)}</p>{/if}
        <button class="pairbtn" disabled={busy} onclick={() => run(() => linkApi.pairBegin())}>{PAIR_DEVICE}</button>
        <button class="pairbtn" disabled={busy} onclick={() => (entering = true)}>{ENTER_CODE}</button>
        {#if current}
          <button class="link" disabled={busy} onclick={() => run(() => linkApi.forget(current!.id))}>Forget {current.name}</button>
          {#if current.pair_key === false}<p class="caption">{OLD_PAIRING}</p>{/if}
        {/if}
        <span class="spacer"></span>
        <label class="share">
          <input type="checkbox" role="switch" checked={sharing.on} onchange={(e) => run(() => linkApi.serve((e.currentTarget as HTMLInputElement).checked))} />
          <span>{SHARE_SWITCH}</span>
        </label>
        {#if sharing.on || sharing.keep}
          <label class="share">
            <input type="checkbox" checked={!!sharing.keep} onchange={(e) => run(() => linkApi.keep((e.currentTarget as HTMLInputElement).checked))} />
            <span>{KEEP_SHARING}</span>
          </label>
          <label class="share">
            <input type="checkbox" checked={sharing.remote !== false} onchange={(e) => run(() => linkApi.remote((e.currentTarget as HTMLInputElement).checked))} />
            <span>{REMOTE_SWITCH}</span>
          </label>
        {/if}
        {#if sharing.error}<p class="caption bad" role="alert">{sharing.error}</p>{/if}
        {#if sharing.active}
          <p class="caption" aria-live="polite">{sharing.peer?.name
              ? `Connected to ${sharing.peer.name}`
              : `Your paired devices can copy with this Mac while ${sharing.keep ? 'simple-capture' : 'this sheet'} is open.`}</p>
        {/if}
      </aside>

      <section class="main">
        {#if !devices.length}
          <div class="state">
            <Icon name="devices" size={22} />
            <p>No device is paired with this Mac.</p>
            <p class="caption">Choose “{PAIR_DEVICE}” here and type the code it shows on your iPhone, iPad or other Mac. Both need to be on the same Wi-Fi.</p>
          </div>
        {:else if current && !current.online}
          <div class="state">
            <p>{current.name} isn’t nearby.</p>
            {#if kind === 'Mac'}
              <p class="caption">On it, open Copy with Your Devices and turn on “{SHARE_SWITCH}”. Both need to be on the same Wi-Fi.</p>
            {:else}
              <p class="caption">Open simple-capture on your {kind} with Your Devices on, and keep it unlocked on the same Wi-Fi.</p>
            {/if}
          </div>
        {:else if current}
          {#if send}
            <div class="send">
              <span class="caption">Send “{send.title}” ({formatBytes(send.bytes)}) to {current.name}.</span>
              <button class="primary" disabled={busy} onclick={() => run(() => linkApi.pushProject(current!.id, folderName(send!.dir)))}>Send</button>
            </div>
          {/if}

          <h3>Projects</h3>
          {#if projects?.error}<p class="caption bad">{listingErrorText(projects.error, devices, device)}</p>{/if}
          {#if loading && !projects}<p class="caption muted">Asking {current.name}…</p>{/if}
          <ul class="projects">
            {#each projects?.items ?? [] as p (p.id)}
              {const poster = $derived(linkPosterUrl(current.id, p))}
              <li>
                <div class="poster">
                  {#if poster}<img src={poster} alt="" loading="lazy" />{/if}
                  <span class="len tnum">{formatElapsed(p.duration_ns)}</span>
                  {#if p.on_mac === 'same'}<span class="badge">{ALREADY_ON_MAC}</span>{/if}
                </div>
                <span class="name" title={p.title}>{p.title}</span>
                <span class="caption tnum">{whenLabel(p.created_at)} · {formatBytes(p.bytes)}</span>
                {#if otherCopyText(p.other)}<span class="caption">{otherCopyText(p.other)}</span>{/if}
                {#if p.state !== 'ready'}
                  <span class="caption muted">{p.state === 'recording' ? 'Still recording' : `Busy on the ${kind}`}</span>
                {:else if p.on_mac !== 'same'}
                  <button disabled={busy} onclick={() => run(() => linkApi.pull(current!.id, p.id))}>{p.on_mac === 'other' ? 'Copy Again' : COPY_HERE}</button>
                {/if}
              </li>
            {:else}
              {#if projects}<p class="caption muted">No projects on {current.name}.</p>{/if}
            {/each}
          </ul>

          <h3>Videos</h3>
          {#if videos?.error}<p class="caption bad">{videos.error.code === 'unknown_type' ? `Update simple-capture on your ${kind} to copy its videos.` : listingErrorText(videos.error, devices, device)}</p>{/if}
          <ul class="videos">
            {#each videos?.items ?? [] as v (v.id)}
              <li>
                <Icon name="film" size={14} />
                <span class="name" title={v.name}>{v.name}</span>
                <span class="caption tnum">{whenLabel(v.created_at)} · {formatBytes(v.bytes)}</span>
                <button disabled={busy} onclick={() => run(() => linkApi.pullExport(current!.id, v.id))}>{COPY_HERE}</button>
              </li>
            {:else}
              {#if videos && !videos.error}<p class="caption muted">No exported videos on {current.name}.</p>{/if}
            {/each}
          </ul>
          <div class="row start">
            <button disabled={busy} onclick={() => run(() => linkApi.pushVideo(current!.id))}><Icon name="export" size={14} />{SEND_VIDEO}</button>
          </div>
        {/if}
      </section>
    </div>
  {/if}

  {#each served as t (t.id)}
    {const p = $derived(servedProgress[t.id] ?? null)}
    <footer class="progress served" aria-live="polite">
      <Icon name={t.dir === 'receiving' ? 'phone' : 'export'} size={14} />
      <span class="caption sel">{servedText(t, p)}</span>
      <progress max="100" value={servedPct(p?.done_bytes ?? t.done_bytes, p?.total_bytes ?? t.total_bytes)} aria-label={t.dir === 'receiving' ? 'Receiving progress' : 'Copying progress'}></progress>
    </footer>
  {/each}
  {#if transfer}
    <footer class="progress" aria-live="polite">
      <span class="caption sel">
        {transfer.op === 'push' ? `Sending “${transfer.title}”` : `Copying “${transfer.title}”`}
        {progress ? ` · ${formatBytes(progress.done_bytes)} of ${formatBytes(progress.total_bytes)}` : ''}
        {eta && !transfer.paused ? ` · ${eta}` : ''}
      </span>
      {#if transfer.paused}<span class="caption warn-text">{PAUSED}</span>{/if}
      <progress max="100" value={pct} aria-label="Copy progress"></progress>
      <button onclick={() => run(() => linkApi.cancel())}>Cancel</button>
    </footer>
  {:else if result && said}
    <footer class="done" aria-live="polite">
      <Icon name={result.ok || result.already ? 'check' : 'warning'} size={14} />
      <span class="caption sel">{said}</span>
      {#if savable(result)}
        {#if saved && savedFrom === result.path}
          <span class="caption">Saved.</span>
          <button onclick={() => api.reveal(saved!)}>{revealLabel()}</button>
        {:else}
          <button class="primary" onclick={() => api.reveal(result!.path!)}>{revealLabel()}</button>
          <button onclick={() => saveVideo(result!)}>Save…</button>
        {/if}
      {:else if !result.ok && result.resumable}
        <button onclick={() => retry(result!)}>Try Again</button>
      {/if}
    </footer>
  {/if}
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: #0004;
  }
  .sheet {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(760px, 94vw);
    height: min(560px, 90vh);
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    background: var(--window-bg, var(--bg));
    box-shadow: 0 12px 40px #0006;
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 16px;
    border-bottom: 1px solid var(--separator);
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 14px;
  }
  h3 {
    margin: 10px 0 6px;
    font-size: 12px;
  }
  .spacer {
    flex: 1;
  }
  .warn {
    margin: 8px 16px 0;
  }
  .state {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 4px;
    padding: 24px;
    text-align: center;
  }
  .state p {
    margin: 0;
    max-width: 440px;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  aside {
    width: 190px;
    flex: none;
    padding: 10px;
    border-right: 1px solid var(--separator);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .devices {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .device {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    justify-content: flex-start;
  }
  li.on .device {
    background: var(--fill-2, var(--fill));
  }
  .dname {
    flex: 1;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--label-3, #8888);
  }
  .dot.online {
    background: var(--green);
  }
  .code {
    margin: 0 0 10px;
    font-size: 26px;
    font-weight: 600;
    letter-spacing: 0.08em;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }
  .code-input {
    width: 220px;
    font-size: 20px;
    text-align: center;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }
  .row.center {
    justify-content: center;
  }
  aside h3 {
    margin: 0 0 2px;
  }
  .share {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    font-size: 12px;
  }
  .link {
    background: none;
    box-shadow: none;
    color: var(--accent-ink);
    padding: 0;
    justify-content: flex-start;
  }
  .main {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 6px 16px 12px;
    display: flex;
    flex-direction: column;
  }
  .send {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--fill);
  }
  .send .caption {
    flex: 1;
  }
  .projects {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 12px;
  }
  .projects li {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .projects button {
    margin-top: 4px;
    align-self: flex-start;
  }
  .poster {
    position: relative;
    aspect-ratio: 16 / 10;
    border-radius: 7px;
    overflow: hidden;
    background: var(--fill-3, #0002);
  }
  .poster img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #000;
  }
  .len {
    position: absolute;
    right: 6px;
    bottom: 6px;
    padding: 1px 6px;
    border-radius: 5px;
    background: #000a;
    color: #fff;
    font-size: 11px;
  }
  .badge {
    position: absolute;
    left: 6px;
    top: 6px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--green);
    color: #fff;
    font-size: 10.5px;
    font-weight: 600;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .videos {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .videos li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 0;
    border-bottom: 1px solid var(--separator);
  }
  .videos .name {
    flex: 1;
    min-width: 0;
  }
  .row {
    display: flex;
    gap: 8px;
    justify-content: flex-end;
    margin-top: 10px;
  }
  .row.start {
    justify-content: flex-start;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 16px 12px;
    border-top: 1px solid var(--separator);
  }
  .sel {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  progress {
    width: 140px;
  }
  .bad {
    color: var(--red);
  }
  .warn-text {
    color: var(--warn-label);
  }
</style>
