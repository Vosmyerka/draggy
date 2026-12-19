import '../../app.css';
import { mount } from 'svelte';
import MainApp from './MainApp.svelte';

mount(MainApp, {
  target: document.getElementById('app')!,
});
