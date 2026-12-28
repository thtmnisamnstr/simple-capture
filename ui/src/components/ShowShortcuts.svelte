<script lang="ts">
  import { api } from '../lib/api.ts';
  import type { PermissionStatus } from '../lib/types.ts';

  let { value = $bindable(), status, onstatus }: {
    value: boolean | undefined;
    status: PermissionStatus;
    onstatus: (s: PermissionStatus) => void;
  } = $props();

  const blocked = $derived(value === true && status !== 'granted');

  async function turned() {
    if (blocked) onstatus(await api.requestPermission('keyboard').catch(() => status));
  }
</script>

<div class="group">
  <div class="grow">
    <label class="glabel" for="show-shortcuts">Show keyboard shortcuts</label>
    <div class="gcontrol">
      <input id="show-shortcuts" type="checkbox" class="switch" bind:checked={() => value ?? false, (on) => (value = on)} onchange={() => void turned()} />
    </div>
  </div>
  {#if blocked}
    <div class="grow">
      <span class="glabel" role="status">Seeing shortcuts needs Input Monitoring permission. Without it, recordings work as before.</span>
      <div class="gcontrol"><button onclick={() => void api.openPermissionSettings('keyboard')}>Open Settings</button></div>
    </div>
  {/if}
</div>
<p class="caption note">New recordings show the shortcuts you press, like ⌘C, as text you can change in the editor. Only shortcuts are noted, never what you type.</p>
