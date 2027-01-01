<script lang="ts">
  import { onMount } from 'svelte';
  import { tooltip } from '@3pino/ui-kit-web/tooltip';
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import X from '@lucide/svelte/icons/x';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import Toggle from '@3pino/ui-kit-web/Toggle.svelte';
  import { details, history } from '../lib/history.svelte';
  import { ui } from '../lib/ui.svelte';
  import VirtualList from './VirtualList.svelte';

  onMount(() => void history.load());

  async function clear() {
    const ok = await ui.confirm({
      title: '学習履歴をすべて削除',
      body: 'すべての学習履歴を削除します。元に戻せません。',
      okLabel: '削除する',
      danger: true,
    });
    if (ok) await history.clear();
  }
</script>

<div class="page">
  <PanelBar>
    <h1 class="page-title">学習履歴{#if history.loaded && !history.disabled}<span class="count">{history.commits.length} 件</span>{/if}</h1>
    {#snippet actions()}
      <IconButton label="再読み込み" icon={RefreshCw} onclick={() => history.load()} />
      <Button icon={Trash2} disabled={history.commits.length === 0} onclick={clear}>すべて削除…</Button>
    {/snippet}
  </PanelBar>

  {#if history.disabled}
    <div class="page-notes"><p class="page-empty">学習は無効です（settings.jsonc の learning）。</p></div>
  {:else}
    <div class="page-head">
      <div class="page-tools">
        <TextInput class="filter" bind:value={history.filter} placeholder="絞り込み" aria-label="絞り込み" />
        <span class="grow"></span>
        <label class="toggle-label" {@attach tooltip('すべてのアプリで新しい学習を停止する。履歴は変換に使い続ける。')}>
          <Toggle label="学習を一時停止" checked={history.paused} onchange={(paused) => history.setPaused(paused)} />
          学習を一時停止
        </label>
      </div>
      {#if history.error}
        <div class="page-notes"><StatusLine kind="error">{history.error}</StatusLine></div>
      {/if}
    </div>
    <div class="page-body">
      <div class="table">
        <div class="table-head history-columns"><span></span><span>表記</span><span>読み</span></div>
        {#if history.loaded && history.visible.length === 0}
          <p class="page-empty">{history.filter ? '一致する履歴がありません。' : '履歴はまだありません。'}</p>
        {:else}
          <VirtualList items={history.visible} rowHeight={28} key={(commit) => commit.id}>
            {#snippet row(commit)}
              <div class="table-row history-columns">
                <IconButton label="この確定が教えた内容を削除" icon={X} iconSize={14} onclick={() => history.forget(commit.id)} />
                <span class="cell-text selectable" {@attach tooltip(details(commit))}
                  >{#each commit.parts as part}<span class:cell-manual={part.manual}>{part.surface}</span>{/each}</span
                >
                <span class="cell-text cell-muted selectable">{commit.reading}</span>
              </div>
            {/snippet}
          </VirtualList>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  :global(.history-columns) {
    grid-template-columns: 30px minmax(0, 3fr) minmax(0, 2fr);
    column-gap: var(--space-3);
  }
  :global(.history-columns .icon-btn) {
    width: 24px;
    height: 24px;
  }
</style>
