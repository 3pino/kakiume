<script lang="ts">
  import { onMount, tick } from 'svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FolderPlus from '@lucide/svelte/icons/folder-plus';
  import Plus from '@lucide/svelte/icons/plus';
  import Redo2 from '@lucide/svelte/icons/redo-2';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { parseKeys, showToken } from '../lib/keys';
  import { romaji, titleOf, type Group, type Line } from '../lib/romaji.svelte';
  import { cellId, move, rowsOf, step, valueOf, type CellRef, type Direction, type Field } from '../lib/romajiGrid';
  import { ui } from '../lib/ui.svelte';
  import KeyCapture from './KeyCapture.svelte';

  const filtering = $derived(romaji.filter.trim() !== '');
  const isClosed = (key: number) => !filtering && romaji.closed.has(key);

  // 画面に出ているセル（上から下、左から右）。矢印キー・Tab・Enter はこの並びで動く
  const rows = $derived(
    romaji.groups
      .filter((group) => !isClosed(group.key))
      .flatMap((group) => romaji.visible(group).flatMap((line) => rowsOf(line))),
  );
  const lineOf = (key: number) => romaji.lines.find((l) => l.key === key);

  /** 選んでいるセルの印（`cellId`） */
  let active = $state<string | null>(null);
  /** 「次の入力」を開いている項目（`行:項目`）。空のままでも入力欄で見せる（フォーカスが外れて空なら閉じる） */
  let openPending = $state.raw<Set<string>>(new Set());
  /** キーを入力しているところ。`fresh`: 足したばかりの行・項目（何も入れずにやめると取り消す） */
  let capture = $state<{ line: Line; index: number; fresh: 'line' | 'item' | null } | null>(null);

  onMount(() => {
    void romaji.load();
    window.addEventListener('keydown', onUndoKey);
    return () => window.removeEventListener('keydown', onUndoKey);
  });

  const refOf = (element: HTMLElement): CellRef => ({
    line: Number(element.dataset.line),
    field: element.dataset.field as Field,
    index: Number(element.dataset.index),
  });
  const cellElement = (id: string) => document.querySelector<HTMLElement>(`[data-cell="${id}"]`);
  const tabbable = (id: string) => (id === (active ?? (rows[0] ? cellId(rows[0][0]) : null)) ? 0 : -1);
  const pendingKey = (line: number, index: number) => `${line}:${index}`;

  async function select(at: CellRef) {
    const id = cellId(at);
    active = id;
    await tick();
    const element = cellElement(id);
    element?.focus({ preventScroll: true });
    element?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  // ---- 元に戻す・やり直す ----

  /** Ctrl+Z・Ctrl+Shift+Z・Ctrl+Y（メモやグループ名などの入力欄の中は、その欄の元に戻す） */
  function onUndoKey(e: KeyboardEvent) {
    if (capture || !(e.ctrlKey || e.metaKey) || e.altKey) return;
    const k = e.key.toLowerCase();
    if (k !== 'z' && k !== 'y') return;
    const target = e.target as HTMLElement;
    const cell = target.closest<HTMLElement>('[data-cell]');
    if (!cell && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
    e.preventDefault();
    const redo = k === 'y' || e.shiftKey;
    if (cell instanceof HTMLInputElement && !redo) {
      // 入力中の文字がセルの値と違うときは、まず、そのセルの入力を取り消す
      const at = refOf(cell);
      const l = lineOf(at.line);
      if (l && cell.value !== valueOf(l, at.field, at.index)) {
        cell.value = valueOf(l, at.field, at.index);
        cell.select();
        return;
      }
    }
    if (redo) redoEdit();
    else undoEdit();
  }

  // 元に戻す・やり直すと、開いていた「次の入力」は、値のあるものだけに戻る
  function undoEdit() {
    romaji.undo();
    openPending = new Set();
  }
  function redoEdit() {
    romaji.redo();
    openPending = new Set();
  }

  // ---- 入力欄のセル（出力・次の入力）----

  /** 入力欄の文字をセルに書く */
  function commit(input: HTMLInputElement) {
    const at = refOf(input);
    const l = lineOf(at.line);
    if (!l) return;
    romaji.setCell(l, at.field, at.index, input.value);
    input.value = valueOf(l, at.field, at.index);
  }

  function onInputBlur(e: FocusEvent & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    commit(input);
    const at = refOf(input);
    if (at.field === 'pendings' && input.value.trim() === '') {
      const next = new Set(openPending);
      next.delete(pendingKey(at.line, at.index));
      openPending = next;
    }
  }

  // 入力欄に移ったら、文字を全部選ぶ（マウスで押したときも、押した位置にキャレットを置かない。すでに移っている欄で押すと、ふつうにキャレットを置く）
  const onInputFocus = (e: FocusEvent & { currentTarget: HTMLInputElement }) => e.currentTarget.select();
  const onInputMouseDown = (e: MouseEvent & { currentTarget: HTMLInputElement }) => {
    if (document.activeElement === e.currentTarget) return;
    e.preventDefault();
    e.currentTarget.focus();
  };

  /** 全部選んだままか、キャレットが端にあるとき、矢印キーでセルを移る */
  function atEdge(input: HTMLInputElement, direction: 'left' | 'right'): boolean {
    const { selectionStart: from, selectionEnd: to, value } = input;
    if (from === 0 && to === value.length) return true;
    return direction === 'left' ? from === 0 && to === 0 : from === value.length && to === value.length;
  }

  const DIRECTIONS: Record<string, Direction> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' };

  function onGridKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    // 日本語入力の変換中の Enter・Esc・矢印は、変換の操作
    if (e.isComposing || e.keyCode === 229) return;
    const element = (e.target as HTMLElement).closest<HTMLElement>('[data-cell]');
    if (!element) return;
    const at = refOf(element);
    const direction = DIRECTIONS[e.key];

    if (element instanceof HTMLInputElement) {
      const go = (to: CellRef) => {
        e.preventDefault();
        commit(element);
        void select(to);
      };
      if (e.key === 'Enter') go(step(rows, at, e.shiftKey ? -1 : 1));
      else if (e.key === 'Tab') {
        const to = step(rows, at, e.shiftKey ? -1 : 1);
        if (cellId(to) !== cellId(at)) go(to);
      } else if (direction === 'up' || direction === 'down') go(move(rows, at, direction));
      else if (direction && atEdge(element, direction)) go(move(rows, at, direction));
      else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        const l = lineOf(at.line);
        if (l) element.value = valueOf(l, at.field, at.index);
        element.select();
      }
      return;
    }

    if (direction) {
      e.preventDefault();
      void select(move(rows, at, direction));
    } else if (e.key === 'Tab') {
      const to = step(rows, at, e.shiftKey ? -1 : 1);
      if (cellId(to) !== cellId(at)) {
        e.preventDefault();
        void select(to);
      }
    } else if (e.key === 'Enter' || e.key === 'F2' || e.key === ' ') {
      e.preventDefault();
      begin(at);
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && at.field === 'keys') {
      e.preventDefault();
      removeItem(at);
    }
  }

  /** キーのセルは、キー入力のダイアログを開く。閉じている「次の入力」は、入力欄にする */
  async function begin(at: CellRef) {
    const l = lineOf(at.line);
    if (!l) return;
    if (at.field === 'keys') {
      active = cellId(at);
      capture = { line: l, index: at.index, fresh: null };
    } else if (at.field === 'pendings') {
      openPending = new Set(openPending).add(pendingKey(at.line, at.index));
      await select(at);
    }
  }

  /** キーのセルで Delete: その項目（対の出力・次の入力も）を消す。キーがなくなれば、行ごと消える */
  function removeItem(at: CellRef) {
    const l = lineOf(at.line);
    if (!l) return;
    const below = move(rows, at, 'down');
    const above = move(rows, at, 'up');
    const remaining = l.keys.length - 1;
    romaji.removeItem(l, at.index);
    if (remaining > 0) void select({ line: l.key, field: 'keys', index: Math.min(at.index, remaining - 1) });
    else {
      // 行ごと消えたときは、隣の行を選ぶ
      const to = cellId(below) !== cellId(at) && below.line !== at.line ? below : above;
      if (to.line !== at.line) void select(to);
    }
  }

  // ---- 行・項目・グループ ----

  function addRule(group: Group) {
    if (isClosed(group.key)) romaji.toggle(group.key);
    const line = romaji.addRule(group);
    capture = { line, index: 0, fresh: 'line' };
  }

  function addItem(l: Line) {
    capture = { line: l, index: romaji.addItem(l), fresh: 'item' };
  }

  async function addGroup() {
    const title = romaji.addGroup();
    await tick();
    const target = document.querySelector<HTMLElement>(`[data-title="${title.key}"]`);
    target?.scrollIntoView({ block: 'nearest' });
    target?.querySelector('input')?.select();
  }

  async function removeGroup(group: Group) {
    if (group.items.length > 0) {
      const count = group.items.reduce((n, l) => n + l.keys.length, 0);
      const ok = await ui.confirm({
        title: 'グループを削除',
        body: `「${group.title ? titleOf(group.title) : '見出しなし'}」と、その中の ${count} 個の規則を削除します（保存するまでファイルは変わりません）。`,
        okLabel: '削除する',
        danger: true,
      });
      if (!ok) return;
    }
    romaji.removeGroup(group);
  }

  function saveKey(text: string) {
    if (!capture) return;
    const { line, index, fresh } = capture;
    capture = null;
    romaji.setKey(line, index, text, fresh !== null);
    // 足したばかりのときは、続けて出力を入れる
    void select({ line: line.key, field: fresh ? 'outputs' : 'keys', index });
  }

  function cancelKey() {
    if (!capture) return;
    const { line, index, fresh } = capture;
    capture = null;
    // 足したばかりの行・項目は、何も入れずにやめると、足す前に戻す
    if (fresh) romaji.rollback();
    else void select({ line: line.key, field: 'keys', index });
  }
</script>

{#snippet keyCell(l: Line, index: number)}
  {@const id = cellId({ line: l.key, field: 'keys', index })}
  {@const text = l.keys[index]}
  {@const keys = parseKeys(text)}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="cell"
    class:cell-active={active === id}
    role="gridcell"
    tabindex={tabbable(id)}
    data-cell={id}
    data-line={l.key}
    data-field="keys"
    data-index={index}
    aria-label={`キー: ${text || '未設定'}`}
    title="Enter でキーを入力、Delete でこの項目を消す"
    onclick={() => void select({ line: l.key, field: 'keys', index })}
    ondblclick={() => void begin({ line: l.key, field: 'keys', index })}
  >
    {#if text === ''}
      <span class="cell-hint">キー…</span>
    {:else if keys}
      {#each keys.tokens as token, i}
        {#if i > 0 && keys.seps[i - 1] !== ''}<span class="key-sep">{keys.seps[i - 1]}</span>{/if}
        <kbd class="kbd key-chip">{showToken(token, romaji.names)}</kbd>
      {/each}
    {:else}
      <kbd class="kbd key-chip key-unknown" title="読めないキー列">{text}</kbd>
    {/if}
  </div>
{/snippet}

{#snippet textCell(l: Line, field: 'outputs' | 'pendings', index: number)}
  {@const id = cellId({ line: l.key, field, index })}
  <input
    class="input cell-input"
    class:cell-active={active === id}
    class:cell-small={field === 'pendings'}
    tabindex={tabbable(id)}
    data-cell={id}
    data-line={l.key}
    data-field={field}
    data-index={index}
    value={valueOf(l, field, index)}
    placeholder={field === 'outputs' ? '出力' : '次の入力'}
    aria-label={field === 'outputs' ? '出力' : '次の入力'}
    autocomplete="off"
    spellcheck="false"
    onfocus={onInputFocus}
    onblur={onInputBlur}
    onmousedown={onInputMouseDown}
  />
{/snippet}

{#snippet pendingCell(l: Line, index: number)}
  {#if valueOf(l, 'pendings', index) !== '' || openPending.has(pendingKey(l.key, index))}
    {@render textCell(l, 'pendings', index)}
  {:else}
    {@const id = cellId({ line: l.key, field: 'pendings', index })}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="cell cell-add"
      class:cell-active={active === id}
      role="gridcell"
      tabindex={tabbable(id)}
      data-cell={id}
      data-line={l.key}
      data-field="pendings"
      data-index={index}
      aria-label="次の入力を足す"
      title="出力のあと、次の入力に残す文字を足す（BB → っ を出して B を残す、など）"
      onclick={() => void begin({ line: l.key, field: 'pendings', index })}
    >
      <Plus size={12} /> 次の入力
    </div>
  {/if}
{/snippet}

{#snippet lineView(l: Line)}
  <div class="line-card">
    <div class="card-items">
      {#each l.keys as _, i}
        <div class="card-item">
          {@render keyCell(l, i)}
          {@render textCell(l, 'outputs', i)}
          {@render pendingCell(l, i)}
        </div>
      {/each}
      <IconButton label="項目を足す（キーと出力の組を、この行にもう 1 つ）" icon={Plus} iconSize={15} onclick={() => addItem(l)} />
    </div>
  </div>
{/snippet}

{#snippet groupView(group: Group)}
  {#if !filtering || romaji.visible(group).length > 0}
    {@const closed = isClosed(group.key)}
    <div class="tree-block">
      <div class="tree-heading" data-title={group.title?.key}>
        <button class="tree-toggle" onclick={() => romaji.toggle(group.key)} aria-expanded={!closed} aria-label={closed ? '開く' : '閉じる'}>
          {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
        </button>
        {#if group.title}
          {@const title = group.title}
          <input class="tree-title" value={titleOf(title)} oninput={(e) => romaji.setTitle(title, e.currentTarget.value)} placeholder="グループの名前" aria-label="グループの名前" />
        {:else}
          <span class="tree-title tree-title-fixed tree-untitled">（グループ名なし）</span>
        {/if}
        <span class="tree-count">{group.items.reduce((n, l) => n + l.keys.length, 0)} 規則</span>
        <IconButton label="このグループに規則を追加" icon={Plus} iconSize={15} onclick={() => addRule(group)} />
        <IconButton label="このグループを削除" icon={Trash2} iconSize={15} onclick={() => removeGroup(group)} />
      </div>
      {#if !closed}
        {#each group.notes as note (note.key)}
          <div class="tree-comment selectable">{titleOf(note)}</div>
        {/each}
        {#each romaji.visible(group) as l (l.key)}
          {@render lineView(l)}
        {/each}
      {/if}
    </div>
  {/if}
{/snippet}

<div class="page">
  <PanelBar>
    <h1 class="page-title">ローマ字表{#if romaji.loaded && !romaji.disabled}<span class="count">{romaji.ruleCount} 規則</span>{/if}</h1>
    {#snippet actions()}
      <IconButton label="元に戻す（Ctrl+Z）" icon={Undo2} iconSize={16} disabled={!romaji.canUndo} onclick={undoEdit} />
      <IconButton label="やり直す（Ctrl+Shift+Z）" icon={Redo2} iconSize={16} disabled={!romaji.canRedo} onclick={redoEdit} />
      <Button icon={RotateCcw} disabled={!romaji.dirty} onclick={() => romaji.discard()}>変更を破棄</Button>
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
      <Button icon={FolderPlus} onclick={addGroup}>グループを追加</Button>
    </div>
    <div class="page-notes">
      {#if romaji.problem}
        <StatusLine kind="error">{romaji.problem}</StatusLine>
      {:else if romaji.error}
        <StatusLine kind="error">{romaji.error}</StatusLine>
      {:else}
        <StatusLine kind="muted">
          {romaji.notice || '矢印キー・Tab・Enter でセルを移る。出力・次の入力は、移るとそのまま入力できる（Esc で取り消し）。キーは Enter で入力、Delete で項目を消す。Ctrl+Z で元に戻す。'}
        </StatusLine>
      {/if}
    </div>
    <div class="page-body">
      <div class="tree">
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div
          class="tree-scroll"
          role="grid"
          tabindex="-1"
          aria-label="ローマ字表"
          onkeydown={onGridKey}
          onfocusin={(e) => {
            const id = (e.target as HTMLElement).closest<HTMLElement>('[data-cell]')?.dataset.cell;
            if (id) active = id;
          }}
        >
          {#if romaji.hasMemo}
            <textarea
              class="memo"
              rows={Math.min(8, Math.max(2, romaji.memo.split('\n').length))}
              bind:value={romaji.memo}
              placeholder="メモ（ファイルの説明。[romaji] より上に、# 付きのコメントとして保存する）"
              aria-label="メモ"
            ></textarea>
          {/if}
          {#each romaji.groups as group (group.key)}
            {@render groupView(group)}
          {/each}
          {#if romaji.loaded && romaji.ruleCount === 0}
            <p class="empty">規則はまだありません。</p>
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>

{#if capture}
  {#key capture.line.key + ':' + capture.index}
    <KeyCapture value={capture.line.keys[capture.index]} names={romaji.names} onsave={saveKey} oncancel={cancelKey} />
  {/key}
{/if}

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
  .memo {
    display: block;
    box-sizing: border-box;
    width: calc(100% - 2 * var(--space-5));
    margin: var(--space-4) var(--space-5);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text-muted);
    font: inherit;
    font-size: var(--fs-sm);
    resize: vertical;
  }
  .memo:focus {
    border-color: var(--accent);
    outline: none;
  }
  .tree-heading {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-5) 0;
    margin-top: var(--space-3);
  }
  .tree-block:first-child .tree-heading {
    margin-top: 0;
  }
  .tree-title {
    flex: 1;
    min-width: 0;
    padding: var(--space-2) var(--space-3);
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    font-weight: var(--fw-bold);
  }
  input.tree-title:hover {
    border-color: var(--border);
  }
  input.tree-title:focus {
    border-color: var(--accent);
    outline: none;
    background: var(--surface-2);
  }
  .tree-title-fixed {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tree-untitled {
    color: var(--text-muted);
    font-weight: normal;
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
  .tree-comment {
    padding: 0 var(--space-5) var(--space-1) calc(var(--space-5) + 22px);
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: pre-wrap;
  }
  .tree-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }

  /* 規則の行: 項目（キー・出力・次の入力を縦に）を横に並べ、その右に「項目を足す」 */
  .line-card {
    margin: var(--space-2) var(--space-5);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .card-items {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--space-3);
  }
  .card-item {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 92px;
  }

  /* セル: 選んでいるセルは枠で示す。出力・次の入力は、移るとそのまま入力できる */
  .cell,
  .cell-input {
    box-sizing: border-box;
    height: 30px;
    min-width: 0;
    width: 100%;
  }
  .cell {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-3);
    overflow: hidden;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    cursor: default;
    white-space: nowrap;
  }
  .cell:hover {
    border-color: var(--border);
  }
  .cell:focus,
  .cell-active {
    border-color: var(--accent);
    outline: none;
    background: var(--surface-2);
  }
  .cell-input.cell-small {
    height: 24px;
    font-size: var(--fs-sm);
  }
  .cell-add {
    height: 24px;
    color: var(--text-muted);
    font-size: var(--fs-sm);
    opacity: 0.7;
    cursor: pointer;
  }
  .cell-add:hover,
  .cell-add:focus {
    opacity: 1;
  }
  .cell-hint {
    color: var(--text-muted);
    opacity: 0.6;
  }
  .key-chip {
    padding: 0 var(--space-3);
  }
  .key-sep {
    color: var(--accent);
    font-weight: var(--fw-bold);
  }
  .key-unknown {
    color: var(--danger, #e5484d);
  }
</style>
