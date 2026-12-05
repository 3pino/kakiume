<script lang="ts">
  import { onMount } from 'svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Plus from '@lucide/svelte/icons/plus';
  import Save from '@lucide/svelte/icons/save';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import X from '@lucide/svelte/icons/x';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { romaji, type Line } from '../lib/romaji.svelte';

  // 複数の規則を 1 行で書いたもの（s(a, i, u, e, o) など）を開いているか
  const opened = (l: Line) => l.open || romaji.filter.trim() !== '';

  onMount(() => void romaji.load());
</script>

{#snippet rule(l: Line, at: number)}
  {@const r = l.rules[at]}
  <div class="tree-row tree-columns">
    <input class="input" bind:value={r.key} oninput={() => romaji.touch(l)} aria-label="キー" />
    <input class="input" bind:value={r.output} oninput={() => romaji.touch(l)} aria-label="出力" />
    <input class="input" bind:value={r.pending} oninput={() => romaji.touch(l)} aria-label="残す入力" />
    <input class="input" bind:value={r.options} oninput={() => romaji.touch(l)} aria-label="オプション" />
    <IconButton label="この規則を削除" icon={X} iconSize={15} onclick={() => romaji.remove(l, at)} />
  </div>
{/snippet}

<div class="page">
  <PanelBar>
    <h1 class="page-title">ローマ字表{#if romaji.loaded && !romaji.disabled}<span class="count">{romaji.ruleCount} 規則</span>{/if}</h1>
    {#snippet actions()}
      <Button icon={Undo2} disabled={!romaji.dirty} onclick={() => romaji.discard()}>変更を破棄</Button>
      <Button variant="primary" icon={Save} disabled={!romaji.dirty || romaji.problem !== null} onclick={() => romaji.save()}
        >{romaji.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  {#if romaji.disabled}
    <div class="page-notes">
      <p class="empty">settings.lua に romaji = "romaji.tsv" の指定がありません（docs/romaji.md）。</p>
    </div>
  {:else}
    <div class="page-tools">
      <TextInput class="filter" bind:value={romaji.filter} placeholder="絞り込み" aria-label="絞り込み" />
      <Button icon={Plus} onclick={() => romaji.add('romaji')}>規則を追加</Button>
    </div>
    <div class="page-notes">
      {#if romaji.problem}
        <StatusLine kind="error">{romaji.problem}</StatusLine>
      {:else if romaji.error}
        <StatusLine kind="error">{romaji.error}</StatusLine>
      {:else}
        <StatusLine kind="muted">
          {romaji.notice || '複数の規則を 1 行にまとめた行は、開いて編集すると、1 規則ずつの行に書き直して保存します。'}
        </StatusLine>
      {/if}
    </div>
    <div class="page-body">
      <div class="tree">
        <div class="table-head tree-columns"><span>キー</span><span>出力</span><span>残す入力</span><span>オプション</span><span></span></div>
        <div class="tree-scroll">
          {#each romaji.blocks as block (block.key)}
            {@const closed = romaji.closed.has(block.key)}
            <div class="tree-block">
              <!-- ファイルの先頭（見出しの前）は、規則がなければコメントだけを見せる -->
              {#if block.header || block.hasRules}
                <div class="tree-heading">
                  <button class="tree-toggle" onclick={() => romaji.toggle(block.key)} aria-expanded={!closed}>
                    {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
                    <span class="tree-name">[{block.name}]{block.header ? '' : '（見出しなし）'}</span>
                  </button>
                  <IconButton label="規則を追加" icon={Plus} iconSize={15} onclick={() => romaji.add(block.name)} />
                </div>
              {/if}
              {#if !closed}
                {#each romaji.visible(block) as l (l.key)}
                  {#if l.kind === 'comment'}
                    <div class="tree-comment selectable">{l.text}</div>
                  {:else if l.rules.length === 1}
                    {@render rule(l, 0)}
                  {:else}
                    <div class="tree-group">
                      <button class="tree-toggle tree-group-head" onclick={() => (l.open = !l.open)} aria-expanded={opened(l)}>
                        {#if opened(l)}<ChevronDown size={15} />{:else}<ChevronRight size={15} />{/if}
                        <code class="tree-source">{l.text}</code>
                        <span class="tree-count">{l.rules.length} 規則{l.edited ? '（1 規則ずつに書き直す）' : ''}</span>
                      </button>
                      {#if opened(l)}
                        <div class="tree-children">
                          {#each l.rules as _, at}{@render rule(l, at)}{/each}
                        </div>
                      {/if}
                    </div>
                  {/if}
                {/each}
              {/if}
            </div>
          {/each}
          {#if romaji.loaded && romaji.ruleCount === 0}
            <p class="empty">規則はまだありません。</p>
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .tree {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    overflow: hidden;
  }
  .tree-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-bottom: var(--space-4);
  }
  .tree-columns {
    display: grid;
    align-items: center;
    column-gap: var(--space-4);
    padding: 0 var(--space-5);
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr) minmax(0, 1.5fr) minmax(0, 2fr) 36px;
  }
  .tree-row {
    height: 40px;
  }
  .tree-row:hover {
    background: var(--hover);
  }
  .tree-row .input {
    height: 30px;
  }
  .tree-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-2) var(--space-5) 0;
    margin-top: var(--space-3);
    border-top: 1px solid var(--border);
  }
  .tree-block:first-child .tree-heading {
    margin-top: 0;
    border-top: none;
  }
  .tree-toggle {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) 0;
    background: none;
    border: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .tree-name {
    font-weight: var(--fw-bold);
  }
  .tree-comment {
    padding: var(--space-2) var(--space-5);
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: pre-wrap;
  }
  .tree-group-head {
    width: 100%;
    padding: var(--space-2) var(--space-5);
  }
  .tree-source {
    font-family: var(--font-mono, monospace);
  }
  .tree-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .tree-children {
    margin-left: var(--space-6);
    border-left: 2px solid var(--border);
  }
</style>
