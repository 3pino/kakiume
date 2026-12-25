import { mount } from 'svelte';
import { defineBrandIcons } from '@3pino/ui-kit-web';
import './app.css';
import App from './App.svelte';
import { startDiagCapture } from './lib/diagCapture';
import { theme } from './lib/theme.svelte';

startDiagCapture();
// kakiume-logo などの共通のアイコンを、名前で描けるようにする
defineBrandIcons();
// 描く前にテーマを当てる（一瞬だけ違う色が出ないように）
theme.apply();

mount(App, { target: document.getElementById('app')! });
