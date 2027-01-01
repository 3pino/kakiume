<script lang="ts">
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { onDestroy } from 'svelte';
  import { sharedTheme } from '../lib/sharedTheme';

  // 候補窓は WebView の外に描くので、テーマを反映した画像を入力方式の描画で作る（kakiume-preview）。
  let pictures = $state<string[]>([]);
  let failed = $state(false);

  // テーマの選択かファイルが変わるたびに作り直す。画面の明暗ではなく OS に従う窓なので、両方を出す。
  const applied = $derived(JSON.stringify(sharedTheme.state?.css ?? null));
  // 次の画像ができるまでは、前の画像を出しておく
  let shown: string[] = [];
  function show(urls: string[]) {
    shown.forEach((url) => URL.revokeObjectURL(url));
    shown = pictures = urls;
  }
  onDestroy(() => show([]));

  $effect(() => {
    void applied;
    let stale = false;
    Promise.all([false, true].map((dark) => invoke<ArrayBuffer>('candidate_preview', { dark })))
      .then((drawn) => {
        if (stale) return;
        failed = false;
        // 空は、kakiume-preview の無い版
        const pngs = drawn.filter((png) => png.byteLength > 0);
        show(pngs.map((png) => URL.createObjectURL(new Blob([png], { type: 'image/png' }))));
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
  <StatusLine kind="error">候補窓の画像を作成できません</StatusLine>
{:else if pictures.length > 0}
  <Section title="候補窓">
    {#each pictures as picture (picture)}
      <img srcset="{picture} 2x" alt="候補窓" />
    {/each}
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
