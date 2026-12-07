<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { slide } from 'svelte/transition';
  import Check from '@lucide/svelte/icons/check';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FilePen from '@lucide/svelte/icons/file-pen';
  import Plus from '@lucide/svelte/icons/plus';
  import Redo2 from '@lucide/svelte/icons/redo-2';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Table2 from '@lucide/svelte/icons/table-2';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import X from '@lucide/svelte/icons/x';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import Menu from '@3pino/ui-kit-web/Menu.svelte';
  import MenuItem from '@3pino/ui-kit-web/MenuItem.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { api, errorText, type SymbolSection } from '../lib/api';
  import { loadStart } from '../lib/start.svelte';
  import { symbols, type SymbolLine } from '../lib/symbols.svelte';
  import {
    SYMBOLS_MEMO,
    atInputEdge,
    moveSymbol,
    stepSymbol,
    symbolCellId,
    type SymbolCellRef,
    type SymbolDirection,
  } from '../lib/symbolsNav';
  import { ui } from '../lib/ui.svelte';

  const SECTIONS: {
    id: SymbolSection;
    title: string;
    hint: string;
    placeholder: string;
    wide?: boolean;
  }[] = [
    {
      id: 'candidates',
      title: '変換候補（candidates）',
      hint: '同じ行に並べた記号同士を変換候補として切り替えます（左から順に登場）。',
      placeholder: '記号',
    },
    {
      id: 'autocursor',
      title: '自動カーソル移動（autocursor）',
      hint: '確定した文字列に c（または C）を除いた文字列が部分一致するとき、確定後に c の位置へカーソルを戻します。',
      placeholder: '（c）',
      wide: true,
    },
    {
      id: 'pairs',
      title: '組み合わせ（pairs）',
      hint: '同じ行に並べた記号同士は文全体で組みとして扱い、片方を変換すると相手も同じ行の組み合わせに連動して切り替わります。',
      placeholder: '記号',
    },
  ];

  let tableMenu = $state(false);
  const currentTable = $derived(symbols.tables.find((t) => t.current)?.name ?? '');

  const filtering = $derived(symbols.filter.trim() !== '');
  const isClosed = (section: SymbolSection) => !filtering && symbols.closed.has(section);
  const slideMs = () =>
    typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 180;

  const navRows = $derived<SymbolCellRef[][]>([
    ...(symbols.hasMemo ? [[SYMBOLS_MEMO]] : []),
    ...SECTIONS.flatMap((sec) => {
      const list = symbols.rowsOf(sec.id);
      if (isClosed(sec.id) || (filtering && list.length === 0)) return [];
      return list.map((line) => line.items.map((_, idx): SymbolCellRef => ({ kind: 'item', row: line.key, idx })));
    }),
  ]);

  const DIRECTIONS: Record<string, SymbolDirection> = {
    ArrowLeft: 'left',
    ArrowRight: 'right',
    ArrowUp: 'up',
    ArrowDown: 'down',
  };

  async function focusSymbol(target: SymbolCellRef) {
    await tick();
    const el =
      target.kind === 'memo'
        ? document.querySelector<HTMLElement>('[data-sym-memo]')
        : document.querySelector<HTMLElement>(
            `[data-sym-row="${target.row}"][data-sym-idx="${target.idx}"]`,
          );
    el?.focus({ preventScroll: true });
    if (el instanceof HTMLInputElement) el.select();
    el?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  const onInputFocus = (e: FocusEvent & { currentTarget: HTMLInputElement }) => e.currentTarget.select();
  const onInputMouseDown = (e: MouseEvent & { currentTarget: HTMLInputElement }) => {
    if (document.activeElement === e.currentTarget) return;
    e.preventDefault();
    e.currentTarget.focus();
  };

  function onGridKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.isComposing || e.keyCode === 229) return;
    const target = e.target;
    if (!(target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement)) return;
    const direction = DIRECTIONS[e.key];
    if (target instanceof HTMLTextAreaElement && target.hasAttribute('data-sym-memo')) {
      const leaving =
        direction === 'up'
          ? !target.value.slice(0, target.selectionStart).includes('\n')
          : direction === 'down' && !target.value.slice(target.selectionEnd).includes('\n');
      if (!leaving) return;
      const to = moveSymbol(navRows, SYMBOLS_MEMO, direction);
      if (symbolCellId(to) !== symbolCellId(SYMBOLS_MEMO)) {
        e.preventDefault();
        void focusSymbol(to);
      }
      return;
    }
    if (!(target instanceof HTMLInputElement) || !target.dataset.symRow) return;
    const at: SymbolCellRef = {
      kind: 'item',
      row: Number(target.dataset.symRow),
      idx: Number(target.dataset.symIdx),
    };
    if (e.key === 'Enter') {
      e.preventDefault();
      void focusSymbol(stepSymbol(navRows, at, e.shiftKey ? -1 : 1));
      return;
    }
    if (!direction) return;
    if (direction === 'left' || direction === 'right') {
      if (!atInputEdge(target.selectionStart, target.selectionEnd, target.value.length, direction)) return;
    }
    const to = moveSymbol(navRows, at, direction);
    if (symbolCellId(to) !== symbolCellId(at)) {
      e.preventDefault();
      void focusSymbol(to);
    }
  }

  let toasted = '';
  $effect(() => {
    const text = symbols.notice;
    if (text === '') toasted = '';
    else if (!symbols.saving && text !== toasted) {
      toasted = text;
      ui.toast(text);
    }
  });

  onMount(() => {
    void symbols.load();
    const onFocus = () => void symbols.syncOutside();
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        const key = e.key.toLowerCase();
        if (key === 's') {
          e.preventDefault();
          if (symbols.dirty && symbols.problem === null && !symbols.saving) {
            void save();
          }
          return;
        }
        const active = document.activeElement;
        const inInput =
          active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement;
        if (!inInput && key === 'z' && !e.shiftKey) {
          e.preventDefault();
          symbols.undo();
        } else if (!inInput && (key === 'y' || (key === 'z' && e.shiftKey))) {
          e.preventDefault();
          symbols.redo();
        }
      }
    };
    window.addEventListener('focus', onFocus);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('keydown', onKeyDown);
    };
  });

  async function save() {
    if (await symbols.changedOutside()) {
      const ok = await ui.confirm({
        title: 'ファイルが外で変更されています',
        body: '他のアプリで変更された内容を上書きします。保存しますか？',
        okLabel: '上書きして保存',
        danger: true,
      });
      if (!ok) return;
    }
    await symbols.save();
  }

  async function enable() {
    if (await symbols.enable()) {
      await loadStart();
    }
  }

  async function chooseTable(name: string) {
    tableMenu = false;
    if (name === currentTable) return;
    if (symbols.dirty) {
      const ok = await ui.confirm({
        title: '表を切り替えます',
        body: '編集中の変更は保存されません。切り替えますか？',
        okLabel: '切り替える',
        danger: true,
      });
      if (!ok) return;
    }
    if (await symbols.select(name)) {
      await loadStart();
    }
  }

  async function resetToDefault() {
    const ok = await ui.confirm({
      title: '標準の symbols.tsv に戻します',
      body: '編集中の表を標準の内容で置き換えます（保存するまでファイルは変わりません）。',
      okLabel: '標準に戻す',
      danger: true,
    });
    if (!ok) return;
    await symbols.resetToDefault();
  }

  async function openExternal() {
    try {
      await api.symbolsOpen();
    } catch (e) {
      ui.toast(errorText(e), 'error');
    }
  }

  async function addItem(line: SymbolLine) {
    const idx = symbols.addItem(line);
    await tick();
    document
      .querySelector<HTMLInputElement>(`[data-sym-row="${line.key}"][data-sym-idx="${idx}"]`)
      ?.focus();
  }

  async function addRow(section: SymbolSection) {
    const line = symbols.addRow(section);
    await tick();
    const input = document.querySelector<HTMLInputElement>(
      `[data-sym-row="${line.key}"][data-sym-idx="0"]`,
    );
    input?.scrollIntoView({ block: 'nearest' });
    input?.focus();
  }
</script>

<div class="page">
  <PanelBar>
    <h1 class="page-title">記号入力</h1>
    {#snippet actions()}
      {#if !symbols.disabled}
        <IconButton
          label="元に戻す (Ctrl+Z)"
          icon={Undo2}
          disabled={!symbols.canUndo}
          onclick={() => symbols.undo()}
        />
        <IconButton
          label="やり直す (Ctrl+Y)"
          icon={Redo2}
          disabled={!symbols.canRedo}
          onclick={() => symbols.redo()}
        />
        <Button icon={FilePen} onclick={openExternal}>tsv を開く</Button>
        <Button icon={RotateCcw} disabled={!symbols.dirty || symbols.saving} onclick={() => symbols.discard()}
          >変更を破棄</Button
        >
        <Button
          variant="primary"
          icon={Save}
          disabled={!symbols.dirty || symbols.problem !== null || symbols.saving}
          onclick={save}>{symbols.dirty ? '保存 *' : '保存'}</Button
        >
      {/if}
    {/snippet}
  </PanelBar>

  {#if symbols.disabled}
    <div class="page-notes sym-disabled">
      <p class="empty">
        settings.jsonc で記号入力（symbols）が無効になっています。有効にすると、標準の symbols.tsv を使って記号・括弧の変換と自動カーソル移動が使えます。
      </p>
      <div class="sym-disabled-action">
        <Button variant="primary" disabled={symbols.saving} onclick={enable}
          >記号入力を有効にする</Button
        >
      </div>
    </div>
  {:else}
    <div class="page-head">
      <div class="page-tools">
        <TextInput
          class="filter"
          bind:value={symbols.filter}
          placeholder="絞り込み"
          aria-label="絞り込み"
        />
        <Button icon={RotateCcw} onclick={resetToDefault}>標準に戻す</Button>
        <div class="tools-spacer"></div>
        <div class="table-picker">
          <Button icon={Table2} disabled={symbols.saving} onclick={() => (tableMenu = !tableMenu)}
            >{currentTable || '表'}<ChevronDown size={14} /></Button
          >
          {#if tableMenu}
            <Menu label="使う記号表" class="table-menu" onclose={() => (tableMenu = false)}>
              {#each symbols.tables as table (table.name)}
                <MenuItem icon={table.current ? Check : undefined} onclick={() => void chooseTable(table.name)}>{table.name}</MenuItem>
              {/each}
            </Menu>
          {/if}
        </div>
      </div>
      {#if symbols.problem || symbols.error || symbols.external}
        <div class="page-notes">
          {#if symbols.problem}
            <StatusLine kind="error">{symbols.problem}</StatusLine>
          {:else if symbols.error}
            <StatusLine kind="error">{symbols.error}</StatusLine>
          {:else}
            <StatusLine kind="warn">
              ファイルが外で変更されました。編集中の変更があるため、読み込んでいません。
              <Button onclick={() => symbols.discard()}>変更を捨てて読み直す</Button>
            </StatusLine>
          {/if}
        </div>
      {/if}
    </div>

    <div class="page-body">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="sym-scroll scroll" onkeydown={onGridKey}>
        {#if symbols.hasMemo}
          <textarea
            class="memo"
            data-sym-memo
            rows={Math.min(6, Math.max(2, symbols.memo.split('\n').length))}
            bind:value={symbols.memo}
            placeholder="メモ（ファイル先頭のコメント）"
            aria-label="メモ"
          ></textarea>
        {/if}

        {#each SECTIONS as sec (sec.id)}
          {@const closed = isClosed(sec.id)}
          {@const rows = symbols.rowsOf(sec.id)}
          {#if !filtering || rows.length > 0}
            <div class="sym-section">
              <div class="sym-heading">
                <button
                  class="sym-toggle"
                  onclick={() => symbols.toggle(sec.id)}
                  aria-expanded={!closed}
                  aria-label={closed ? '開く' : '閉じる'}
                >
                  {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
                  <span class="sym-title">{sec.title}</span>
                </button>
                <span class="sym-count">{symbols.countOf(sec.id)} 行</span>
                <Button icon={Plus} onclick={() => addRow(sec.id)}>行を追加</Button>
              </div>
              {#if !closed}
                <div class="sym-body" transition:slide={{ duration: slideMs() }}>
                  <p class="sym-hint">{sec.hint}</p>
                  {#each rows as line (line.key)}
                    <div class="sym-card">
                      <div class="sym-items">
                        {#each line.items as item, idx}
                          <div class="sym-chip" class:sym-chip-wide={sec.wide}>
                            <input
                              class="input sym-input"
                              data-sym-row={line.key}
                              data-sym-idx={idx}
                              value={item}
                              placeholder={sec.placeholder}
                              aria-label={`${sec.title} ${idx + 1}`}
                              autocomplete="off"
                              spellcheck="false"
                              onfocus={onInputFocus}
                              onmousedown={onInputMouseDown}
                              oninput={(e) => symbols.setItem(line, idx, e.currentTarget.value)}
                            />
                            <button
                              type="button"
                              class="sym-del"
                              title="この項目を削除"
                              aria-label="この項目を削除"
                              onclick={() => symbols.removeItem(line, idx)}
                            >
                              <X size={12} />
                            </button>
                          </div>
                        {/each}
                        <IconButton
                          label="項目を足す"
                          icon={Plus}
                          iconSize={15}
                          onclick={() => addItem(line)}
                        />
                      </div>
                      <IconButton
                        label="この行を削除"
                        icon={Trash2}
                        iconSize={15}
                        onclick={() => symbols.removeRow(line)}
                      />
                    </div>
                  {/each}
                  {#if rows.length === 0}
                    <p class="sym-empty">行はまだありません。</p>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .sym-disabled {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding-top: var(--space-6);
  }
  .sym-disabled-action {
    margin-top: var(--space-2);
  }
  .sym-scroll {
    flex: 1;
    min-height: 0;
    padding-bottom: var(--space-6);
  }
  .sym-section {
    margin-top: var(--space-3);
  }
  .sym-body {
    overflow: hidden;
  }
  .sym-heading {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-5) 0;
  }
  .sym-toggle {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) 0;
    background: none;
    border: none;
    color: inherit;
    font: inherit;
    font-weight: var(--fw-bold);
    text-align: left;
    cursor: pointer;
  }
  .sym-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .sym-hint {
    margin: var(--space-1) var(--space-5) var(--space-2);
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .sym-empty {
    margin: var(--space-2) var(--space-5);
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .sym-card {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    margin: var(--space-2) var(--space-5);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .sym-items {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .sym-chip {
    position: relative;
    width: 56px;
  }
  .sym-chip-wide {
    width: 78px;
  }
  .sym-input {
    box-sizing: border-box;
    width: 100%;
    height: 30px;
    padding: 0 20px 0 var(--space-2);
    text-align: center;
  }
  .sym-del {
    position: absolute;
    top: 50%;
    right: 3px;
    transform: translateY(-50%);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    opacity: 0;
    cursor: pointer;
  }
  .sym-chip:hover .sym-del,
  .sym-chip:focus-within .sym-del {
    opacity: 0.75;
  }
  .sym-del:hover {
    opacity: 1 !important;
    background: var(--hover);
    color: inherit;
  }
</style>
