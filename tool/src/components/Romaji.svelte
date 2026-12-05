<script lang="ts">
  import { onMount, tick } from 'svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FolderPlus from '@lucide/svelte/icons/folder-plus';
  import Plus from '@lucide/svelte/icons/plus';
  import Save from '@lucide/svelte/icons/save';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import X from '@lucide/svelte/icons/x';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { parseKeys, showToken } from '../lib/keys';
  import { romaji, titleOf, type Group, type Line } from '../lib/romaji.svelte';
  import {
    cellId,
    move,
    outputMode,
    pendingMode,
    rowsOf,
    setValue,
    step,
    valueOf,
    type CellRef,
    type Direction,
    type Field,
  } from '../lib/romajiGrid';
  import { ui } from '../lib/ui.svelte';
  import KeyCapture from './KeyCapture.svelte';

  const filtering = $derived(romaji.filter.trim() !== '');
  const isClosed = (key: number) => !filtering && romaji.closed.has(key);

  // 画面に出ているセル（上から下、左から右）。矢印キー・Tab はこの並びで動く
  const rows = $derived(
    romaji.groups
      .filter((group) => !isClosed(group.key))
      .flatMap((group) => romaji.visible(group).flatMap((line) => rowsOf(line))),
  );
  const lineOf = (key: number) => romaji.lines.find((l) => l.key === key);

  /** 選んでいるセルの印（`cellId`） */
  let active = $state<string | null>(null);
  /** 編集しているセルの印と、その入力中の文字 */
  let editing = $state<string | null>(null);
  let draft = $state('');
  /** キーを入力しているところ。`fresh`: 足したばかりの行・項目（何も入れずにやめると取り消す） */
  let capture = $state<{ line: Line; index: number; fresh: 'line' | 'item' | null } | null>(null);

  onMount(() => void romaji.load());

  const refOf = (element: HTMLElement): CellRef => ({
    line: Number(element.dataset.line),
    field: element.dataset.field as Field,
    index: Number(element.dataset.index),
  });
  const cellElement = (id: string) => document.querySelector<HTMLElement>(`[data-cell="${id}"]`);
  const tabbable = (id: string) => (id === (active ?? (rows[0] ? cellId(rows[0][0]) : null)) ? 0 : -1);

  async function select(at: CellRef) {
    const id = cellId(at);
    active = id;
    await tick();
    const element = cellElement(id);
    element?.focus({ preventScroll: true });
    element?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  // ---- セルの編集 ----

  /** そのセルを編集する（キーは、キーを押して入力するダイアログ。ほかは、そのセルだけ入力欄にする） */
  function begin(at: CellRef) {
    const l = lineOf(at.line);
    if (!l) return;
    active = cellId(at);
    if (at.field === 'keys') {
      capture = { line: l, index: at.index, fresh: null };
      return;
    }
    draft = valueOf(l, at.field, at.index);
    editing = cellId(at);
  }

  function commit() {
    if (editing === null) return;
    const at = refOf(cellElement(editing) ?? document.body);
    const l = lineOf(at.line);
    editing = null;
    if (l && Number.isFinite(at.line) && draft !== valueOf(l, at.field, at.index)) {
      setValue(l, at.field, at.index, draft);
      romaji.touch(l);
    }
    if (Number.isFinite(at.line)) void select(at);
  }

  function cancelEdit() {
    if (editing === null) return;
    const at = refOf(cellElement(editing) ?? document.body);
    editing = null;
    if (Number.isFinite(at.line)) void select(at);
  }

  function onEditKey(e: KeyboardEvent) {
    // 日本語入力の変換中の Enter・Esc は、変換の操作
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      commit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      cancelEdit();
    } else if (e.key === 'Tab' && editing !== null) {
      e.preventDefault();
      const at = refOf(cellElement(editing) ?? document.body);
      commit();
      void select(step(rows, at, e.shiftKey ? -1 : 1));
    }
  }

  const focusInput = (node: HTMLInputElement) => {
    node.focus();
    node.select();
  };

  const DIRECTIONS: Record<string, Direction> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' };

  /** セルを選んでいるとき（編集中ではないとき）のキー操作 */
  function onGridKey(e: KeyboardEvent) {
    if (editing !== null || e.ctrlKey || e.altKey || e.metaKey) return;
    const element = (e.target as HTMLElement).closest<HTMLElement>('[data-cell]');
    if (!element) return;
    const at = refOf(element);
    const direction = DIRECTIONS[e.key];
    if (direction) {
      e.preventDefault();
      void select(move(rows, at, direction));
    } else if (e.key === 'Tab') {
      const to = step(rows, at, e.shiftKey ? -1 : 1);
      if (cellId(to) !== cellId(at)) {
        e.preventDefault();
        void select(to);
      }
    } else if (e.key === 'Enter' || e.key === 'F2') {
      e.preventDefault();
      begin(at);
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      clear(at);
    }
  }

  /** Delete: 出力・残す入力・オプションは空にする。キーは、その項目（対の出力・残す入力も）を消す */
  function clear(at: CellRef) {
    const l = lineOf(at.line);
    if (!l) return;
    if (at.field === 'keys') {
      const remaining = l.keys.length - 1;
      const below = move(rows, at, 'down');
      const above = move(rows, at, 'up');
      romaji.removeItem(l, at.index);
      if (remaining > 0) void select({ line: l.key, field: 'keys', index: Math.min(at.index, remaining - 1) });
      else {
        // 行ごと消えたときは、隣の行を選ぶ
        const to = cellId(below) !== cellId(at) ? below : above;
        if (cellId(to) !== cellId(at)) void select(to);
      }
      return;
    }
    setValue(l, at.field, at.index, '');
    romaji.touch(l);
  }

  // ---- 行・項目・グループ ----

  async function addRule(group: Group) {
    if (isClosed(group.key)) romaji.toggle(group.key);
    const line = romaji.addRule(group);
    capture = { line, index: 0, fresh: 'line' };
    await tick();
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
    const { line, index } = capture;
    line.keys[index] = text;
    romaji.touch(line);
    capture = null;
    void select({ line: line.key, field: 'keys', index });
  }

  function cancelKey() {
    if (!capture) return;
    const { line, index, fresh } = capture;
    capture = null;
    const blank = (text: string[]) => text.every((t) => t === '');
    // 足したばかりで何も入れていない行・項目は、取り消すと消える
    if (fresh === 'item' && line.keys[index] === '') romaji.removeItem(line, index);
    else if (fresh === 'line' && blank(line.keys) && blank(line.outputs) && blank(line.pendings) && blank(line.options)) romaji.removeLine(line);
    else void select({ line: line.key, field: 'keys', index });
  }
</script>

{#snippet cell(l: Line, field: Field, index: number, label: string)}
  {@const id = cellId({ line: l.key, field, index })}
  {#if editing === id}
    <input
      class="input cell-input"
      data-cell={id}
      data-line={l.key}
      data-field={field}
      data-index={index}
      bind:value={draft}
      use:focusInput
      onkeydown={onEditKey}
      onblur={commit}
      aria-label={label}
    />
  {:else}
    {@const text = valueOf(l, field, index)}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="cell"
      class:cell-active={active === id}
      class:cell-empty={text === ''}
      role="gridcell"
      tabindex={tabbable(id)}
      data-cell={id}
      data-line={l.key}
      data-field={field}
      data-index={index}
      aria-label={`${label}: ${text || '未設定'}`}
      title="選んで Enter で編集"
      onclick={() => void select({ line: l.key, field, index })}
      ondblclick={() => begin({ line: l.key, field, index })}
    >
      {#if field === 'keys'}
        {@const keys = parseKeys(text)}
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
      {:else if text !== ''}
        <span class="cell-text">{text}</span>
      {:else}
        <span class="cell-hint">{field === 'outputs' ? '出力…' : field === 'pendings' ? '—' : 'オプション…'}</span>
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet lineView(l: Line)}
  {#if l.keys.length <= 1}
    <div class="tree-row tree-columns line-row">
      {@render cell(l, 'keys', 0, 'キー')}
      {@render cell(l, 'outputs', 0, '出力')}
      {@render cell(l, 'pendings', 0, '残す入力')}
      {@render cell(l, 'options', 0, 'オプション')}
      <span class="row-actions">
        <IconButton label="項目を足す（キーと出力の組を、この行にもう 1 つ）" icon={Plus} iconSize={15} onclick={() => addItem(l)} />
        <IconButton label="この行を削除" icon={X} iconSize={15} onclick={() => romaji.removeLine(l)} />
      </span>
    </div>
  {:else}
    {@const sharedOutput = outputMode(l) === 'shared'}
    {@const pending = pendingMode(l)}
    <div class="line-card">
      <div class="card-main">
        <div class="card-labels">
          <span>キー</span>
          {#if !sharedOutput}<span>出力</span>{/if}
          {#if pending === 'each'}<span>残す入力</span>{/if}
        </div>
        <div class="card-items">
          {#each l.keys as _, i}
            <div class="card-item">
              {@render cell(l, 'keys', i, 'キー')}
              {#if !sharedOutput}{@render cell(l, 'outputs', i, '出力')}{/if}
              {#if pending === 'each'}{@render cell(l, 'pendings', i, '残す入力')}{/if}
            </div>
          {/each}
        </div>
      </div>
      <div class="card-foot">
        {#if sharedOutput}
          <span class="foot-field">
            <span class="foot-label">出力（全部に同じ）</span>
            {@render cell(l, 'outputs', 0, '出力')}
            <button class="link-button" onclick={() => romaji.toggleShared(l, 'outputs')}>キーごとにする</button>
          </span>
        {:else}
          <button class="link-button" onclick={() => romaji.toggleShared(l, 'outputs')}>出力を全部に同じにする</button>
        {/if}
        <span class="foot-field">
          <span class="foot-label">残す入力{pending === 'shared' ? '（全部に同じ）' : ''}</span>
          {#if pending !== 'each'}{@render cell(l, 'pendings', 0, '残す入力')}{/if}
          {#if pending === 'shared'}
            <button class="link-button" onclick={() => romaji.toggleShared(l, 'pendings')}>キーごとにする</button>
          {:else if pending === 'each'}
            <button class="link-button" onclick={() => romaji.toggleShared(l, 'pendings')}>全部に同じにする</button>
          {/if}
        </span>
        <span class="foot-field">
          <span class="foot-label">オプション</span>
          {@render cell(l, 'options', 0, 'オプション')}
        </span>
        <span class="row-actions">
          <IconButton label="項目を足す" icon={Plus} iconSize={15} onclick={() => addItem(l)} />
          <IconButton label="この行を削除" icon={X} iconSize={15} onclick={() => romaji.removeLine(l)} />
        </span>
      </div>
    </div>
  {/if}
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
      <Button icon={FolderPlus} onclick={addGroup}>グループを追加</Button>
    </div>
    <div class="page-notes">
      {#if romaji.problem}
        <StatusLine kind="error">{romaji.problem}</StatusLine>
      {:else if romaji.error}
        <StatusLine kind="error">{romaji.error}</StatusLine>
      {:else}
        <StatusLine kind="muted">
          {romaji.notice || 'セルを矢印キー・Tab で選び、Enter でそのセルだけ編集（Esc で取り消し）。Delete で内容を消す（キーは項目ごと消す）。'}
        </StatusLine>
      {/if}
    </div>
    <div class="page-body">
      <div class="tree">
        <div class="table-head tree-columns"><span>キー</span><span>出力</span><span>残す入力</span><span>オプション</span><span></span></div>
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div class="tree-scroll" role="grid" tabindex="-1" aria-label="ローマ字表" onkeydown={onGridKey}>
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
  .tree-columns {
    display: grid;
    align-items: center;
    column-gap: var(--space-4);
    padding: 0 var(--space-5);
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr) minmax(0, 1.5fr) minmax(0, 2fr) 64px;
  }
  .tree-row {
    height: 40px;
  }
  .tree-row:hover {
    background: var(--hover);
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

  /* セル: 選んでいるセルは枠で示す。Enter でそのセルだけ入力欄になる */
  .cell,
  .cell-input {
    box-sizing: border-box;
    height: 30px;
    min-width: 0;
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
  .cell-text {
    overflow: hidden;
    text-overflow: ellipsis;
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
  .row-actions {
    display: inline-flex;
    justify-content: flex-end;
    opacity: 0.35;
  }
  .line-row:hover .row-actions,
  .line-card:hover .row-actions,
  .row-actions:focus-within {
    opacity: 1;
  }

  /* 項目が 2 つ以上の行: 項目ごとに、キー・出力・残す入力を縦に並べる */
  .line-card {
    margin: var(--space-2) var(--space-5);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .card-main {
    display: flex;
    gap: var(--space-4);
  }
  .card-labels {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    flex: none;
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .card-labels > span {
    height: 30px;
    display: flex;
    align-items: center;
  }
  .card-items {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    min-width: 0;
  }
  .card-item {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 84px;
  }
  .card-foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-5);
    margin-top: var(--space-2);
    padding-top: var(--space-2);
    border-top: 1px solid var(--border);
  }
  .foot-field {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
  }
  .foot-field .cell {
    min-width: 72px;
    border-color: var(--border);
  }
  .link-button {
    padding: 0;
    background: none;
    border: none;
    color: var(--text-muted);
    font: inherit;
    font-size: var(--fs-sm);
    text-decoration: underline;
    cursor: pointer;
  }
  .link-button:hover {
    color: var(--accent);
  }
  .foot-label {
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .card-foot .row-actions {
    margin-left: auto;
  }
</style>
