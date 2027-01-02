<script lang="ts">
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { onDestroy } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { sharedTheme } from '../lib/sharedTheme';

  // 候補ウィンドウは WebView の外に描くので、テーマを反映した画像を入力方式の描画で作る（kakiume-preview）。
  let picture = $state<string>();
  let failed = $state(false);

  // テーマの選択かファイルが変わるたびに作り直す
  const applied = $derived(JSON.stringify(sharedTheme.state?.css ?? null));
  // 候補ウィンドウの明暗は、ツールの画面の選択ではなく OS に従う
  const dark = new MediaQuery('prefers-color-scheme: dark');
  // 次の画像ができるまでは、前の画像を出しておく
  let shown: string | undefined;
  function show(url: string | undefined) {
    if (shown) URL.revokeObjectURL(shown);
    shown = picture = url;
  }
  onDestroy(() => show(undefined));

  $effect(() => {
    void applied;
    let stale = false;
    invoke<ArrayBuffer>('candidate_preview', { dark: dark.current })
      .then((png) => {
        if (stale) return;
        failed = false;
        // 空は、kakiume-preview の無い版
        show(png.byteLength > 0 ? URL.createObjectURL(new Blob([png], { type: 'image/png' })) : undefined);
      })
      .catch((error) => {
        console.warn('[preview]', error);
        if (!stale) failed = true;
      });
    return () => {
      stale = true;
    };
  });
</script>

{#if failed}
  <StatusLine kind="error">候補ウィンドウの画像を作成できません</StatusLine>
{:else if picture}
  <Section title="候補ウィンドウ">
    <img srcset="{picture} 2x" alt="候補ウィンドウ" />
  </Section>
{/if}

<style>
  img {
    display: block;
    max-width: 100%;
    height: auto;
    align-self: flex-start;
  }
</style>
