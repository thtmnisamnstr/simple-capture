import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { inTauri } from './lib/api.ts';
import { installUiLog } from './lib/uilog.ts';
import { hostOs } from './lib/format.ts';

// The bar and switcher let the window's native material show through. Only macOS gives those
// windows one (apply_material); elsewhere they keep their own background.
if (inTauri() && hostOs() === 'macos') document.documentElement.dataset.native = '';

const target = document.getElementById('app');
if (!target) throw new Error('missing #app');

const app = mount(App, { target });
if (inTauri()) installUiLog(() => window.location.hash.replace(/^#\/?/, '').split('?')[0] || 'panel');
else void import('./lib/mock.ts').then((m) => m.bootMock());

export default app;
