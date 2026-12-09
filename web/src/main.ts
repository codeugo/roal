import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { app } from './lib/state/app.svelte';
import { prefs } from './lib/prefs.svelte';
import { i18n } from './lib/i18n/index.svelte';

prefs.init();
document.documentElement.lang = i18n.locale;

const target = document.getElementById('app');
if (!target) throw new Error('#app mount point missing');

mount(App, { target });
void app.init();
