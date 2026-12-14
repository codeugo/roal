import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { app } from './lib/state/app.svelte';
import { i18n } from './lib/i18n/index.svelte';
import { theme } from './lib/theme.svelte';

document.documentElement.lang = i18n.locale;
theme.apply();

const target = document.getElementById('app');
if (!target) throw new Error('#app mount point missing');

mount(App, { target });
void app.init();
