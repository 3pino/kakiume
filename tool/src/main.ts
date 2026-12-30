import { mount } from 'svelte';
import { defineBrandIcons } from '@3pino/ui-kit-web';
import './app.css';
import App from './App.svelte';
import { startDiagCapture } from './lib/diagCapture';
import { theme } from './lib/theme.svelte';
import { sharedTheme } from './lib/sharedTheme';

startDiagCapture();
// kakiume-logo などの共通のアイコンを、名前で描けるようにする
defineBrandIcons();
// 描く前に明暗を当てる（一瞬だけ違う色が出ないように）
theme.apply();
// 前回のテーマの CSS は、画面を作る前に適用される
void sharedTheme.start();

mount(App, { target: document.getElementById('app')! });
