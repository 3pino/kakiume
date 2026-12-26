<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Plus from '@lucide/svelte/icons/plus';
  import Save from '@lucide/svelte/icons/save';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import X from '@lucide/svelte/icons/x';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { dictionary, type Row } from '../lib/dictionary.svelte';
  import { posLabels } from '../lib/start.svelte';
  import VirtualList from './VirtualList.svelte';

  let list: ReturnType<typeof VirtualList<Row>> | undefined = $state();

  // Scroll to the new row and focus its reading field.
  async function add() {
    dictionary.add(posLabels()[0]);
    const key = dictionary.rows[dictionary.rows.length - 1].key;
    await tick();
    list?.scrollToEnd();
    await tick();
    document.querySelector<HTMLInputElement>(`[data-key="${key}"] input`)?.focus();
  }

  function onRowKey(e: KeyboardEvent, r: Row) {
    if (e.defaultPrevented || e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.isComposing || e.keyCode === 229) return;
    // Keep the native key handling of non-text controls, including the POS select.
    const input = e.target;
    if (!(input instanceof HTMLInputElement)) return;

    if (e.key === 'Enter' || e.key === 'ArrowDown') {
      if (dictionary.visible[dictionary.visible.length - 1]?.key !== r.key) return;
      e.preventDefault();
      if (r.word.reading === '' && r.word.surface === '' && r.word.comment === '') return;
      void add();
      return;
    }

    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
    const right = e.key === 'ArrowRight';
    if (input.selectionStart !== input.selectionEnd || input.selectionStart !== (right ? input.value.length : 0)) return;
    const next = right ? input.nextElementSibling : input.previousElementSibling;
    if (!(next instanceof HTMLInputElement) && !(next instanceof HTMLSelectElement)) return;
    e.preventDefault();
    next.focus();
    if (next instanceof HTMLInputElement) {
      const caret = right ? 0 : next.value.length;
      next.setSelectionRange(caret, caret);
    }
  }

  onMount(() => {
    void dictionary.open();
    void dictionary.loadPos();
  });
</script>

<div class="page">
  <PanelBar>
    <h1 class="page-title">ユーザー辞書{#if dictionary.loaded && !dictionary.disabled}<span class="count">{dictionary.rows.length} 語</span>{/if}</h1>
    {#snippet actions()}
      <Button icon={Undo2} disabled={!dictionary.dirty} onclick={() => dictionary.discard()}>変更を破棄</Button>
      <Button variant="primary" icon={Save} disabled={!dictionary.dirty || dictionary.firstProblem !== null} onclick={() => dictionary.save()}
        >{dictionary.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  {#if dictionary.disabled}
    <div class="page-notes"><p class="page-empty">ユーザー辞書は無効です（settings.jsonc の user_dictionary）。</p></div>
  {:else}
    <div class="page-head">
    <div class="page-tools">
      <TextInput class="filter" bind:value={dictionary.filter} placeholder="絞り込み" aria-label="絞り込み" />
      <Button icon={Plus} onclick={add}>追加</Button>
    </div>
    <div class="page-notes">
      {#if dictionary.hasPos === false}
        <StatusLine kind="error">
          辞書に品詞表がないため、登録した語は変換に使われません。kakiume-dict add-pos で追加してください（docs/tool.md）。
        </StatusLine>
      {/if}
      {#if dictionary.firstProblem}
        <StatusLine kind="error">{dictionary.firstProblem}</StatusLine>
      {:else if dictionary.error}
        <StatusLine kind="error">{dictionary.error}</StatusLine>
      {:else}
        <StatusLine kind="muted">
          {dictionary.notice || '読みはひらがなで入力します。短縮よみは、その読み全体を入力したときに優先されます。'}
        </StatusLine>
      {/if}
    </div>
    </div>
    <div class="page-body">
      <div class="table">
        <div class="table-head dictionary-columns"><span>読み</span><span>表記</span><span>品詞</span><span>コメント</span><span></span></div>
        {#if dictionary.loaded && dictionary.visible.length === 0}
          <p class="page-empty">{dictionary.filter ? '一致する語がありません。' : '語はまだ登録されていません。'}</p>
        {:else}
          <VirtualList bind:this={list} items={dictionary.visible} rowHeight={34} key={(r) => r.key}>
            {#snippet row(r)}
              {@const bad = dictionary.problems.has(r.key)}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div class="table-row dictionary-columns" data-key={r.key} onkeydown={(e) => onRowKey(e, r)}>
                <input class="input" bind:value={r.word.reading} oninput={() => dictionary.check()} aria-label="読み" aria-invalid={bad || undefined} />
                <input class="input" bind:value={r.word.surface} oninput={() => dictionary.check()} aria-label="表記" aria-invalid={bad || undefined} />
                <select class="select" bind:value={r.word.pos} onchange={() => dictionary.check()} aria-label="品詞">
                  {#each posLabels() as label}<option value={label}>{label}</option>{/each}
                </select>
                <input class="input" bind:value={r.word.comment} oninput={() => dictionary.check()} aria-label="コメント" />
                <IconButton label="この語を削除" icon={X} iconSize={14} onclick={() => dictionary.remove(r.key)} />
              </div>
            {/snippet}
          </VirtualList>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  :global(.dictionary-columns) {
    grid-template-columns: minmax(0, 3fr) minmax(0, 3fr) 120px minmax(0, 3fr) 30px;
    column-gap: var(--space-2);
  }
  :global(.table-head.dictionary-columns > span) {
    padding-left: var(--space-2);
  }
  .dictionary-columns .input,
  .dictionary-columns .select {
    height: 28px;
    padding-left: var(--space-2);
    padding-right: var(--space-2);
    border-color: transparent;
    background-color: transparent;
  }
  .dictionary-columns .select {
    padding-right: 26px;
    background-position:
      calc(100% - 14px) 50%,
      calc(100% - 9px) 50%;
  }
  .dictionary-columns .input:hover,
  .dictionary-columns .select:hover {
    border-color: var(--border);
  }
  .dictionary-columns .input:focus,
  .dictionary-columns .select:focus {
    border-color: var(--border-focus);
    background-color: var(--field-focus-bg);
  }
  .dictionary-columns .input[aria-invalid='true'] {
    border-color: var(--danger);
  }
  :global(.dictionary-columns .icon-btn) {
    width: 26px;
    height: 26px;
  }
</style>
