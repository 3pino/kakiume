/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  resolve: process.env.VITEST ? { conditions: ['browser'] } : undefined,
  clearScreen: false,
  server: {
    port: 5185,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  // 共有の部品（UI 部品・土台）は、TypeScript と Svelte のソースのまま配られる。
  // 開発サーバーの依存の事前バンドル（JS だけを想定）には載せず、アプリのソースと同じ変換に通す
  optimizeDeps: { exclude: ['@3pino/ui-kit-web', '@3pino/app-kit-web'] },
  build: { target: 'es2022' },
  test: {
    include: ['src/**/*.test.ts'],
    environment: 'node',
    server: { deps: { inline: [/@3pino\/app-kit-web/] } },
  },
});
