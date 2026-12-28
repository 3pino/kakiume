<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { visibleSlide } from '../lib/slide';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FilePen from '@lucide/svelte/icons/file-pen';
  import Plus from '@lucide/svelte/icons/plus';
  import Redo2 from '@lucide/svelte/icons/redo-2';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import Menu from '@3pino/ui-kit-web/Menu.svelte';
  import MenuItem from '@3pino/ui-kit-web/MenuItem.svelte';
  import Modal from '@3pino/ui-kit-web/Modal.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import Toggle from '@3pino/ui-kit-web/Toggle.svelte';
  import { api, errorText, type CaseRule } from '../lib/api';
  import { matches } from '../lib/filter';
  import { CASE_LABELS, modes, type EditLine, type EditMode } from '../lib/modes.svelte';
  import { ui } from '../lib/ui.svelte';

  const CASES = Object.entries(CASE_LABELS) as [CaseRule, string][];

  let filter = $state('');
  let addMenu = $state(false);
  /** 追加するモードの名前を聞いているところ */
  let naming = $state<{ kind: 'table' | 'dictionary'; name: string } | null>(null);
  let scroller = $state<HTMLElement>();

  const filtering = $derived(filter.trim() !== '');
  const rowsOf = (mode: EditMode): EditLine[] => {
    const rows = mode.lines.filter((line) => line.kind === 'row');
    return filtering ? rows.filter((line) => matches(filter, [line.reading, line.surface])) : rows;
  };
  const isOpen = (mode: EditMode) => (filtering ? rowsOf(mode).length > 0 : modes.opened.has(mode.name));
  const bundled = $derived(modes.bundled.filter((table) => !modes.data.modes.some((m) => m.name === table.name)));
  const nameProblem = $derived.by(() => {
    const name = naming?.name ?? '';
    if (name === '') return null;
    if (/[\s<>:"/\\|?*#]/.test(name)) return '空白と < > : " / \\ | ? * # は使えません';
    if (name.startsWith('.')) return '先頭に . は使えません';
    if (modes.data.modes.some((m) => m.name.toLowerCase() === name.toLowerCase())) return '同じ名前のモードがあります';
    return null;
  });
  const canSlide = () =>
    !(typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches);

  $effect(() => {
    const text = modes.notice;
    if (text !== '' && !modes.saving) {
      modes.notice = '';
      ui.toast(text);
    }
  });

  onMount(() => {
    void modes.open();
    const onFocus = () => void modes.syncOutside();
    const onKeyDown = (e: KeyboardEvent) => {
      if (naming || !(e.ctrlKey || e.metaKey) || e.altKey) return;
      const key = e.key.toLowerCase();
      if (key === 's') {
        e.preventDefault();
        if (modes.dirty && modes.problem === null && !modes.saving) void save();
        return;
      }
      const active = document.activeElement;
      if (active instanceof HTMLInputElement || active instanceof HTMLSelectElement) return;
      if (key === 'z' && !e.shiftKey) {
        e.preventDefault();
        modes.undo();
      } else if (key === 'y' || (key === 'z' && e.shiftKey)) {
        e.preventDefault();
        modes.redo();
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
    if (await modes.changedOutside()) {
      const ok = await ui.confirm({
        title: 'ファイルが外で変更されています',
        body: '他のアプリで変更された内容を上書きします。保存しますか？',
        okLabel: '上書きして保存',
        danger: true,
      });
      if (!ok) return;
    }
    await modes.save();
  }

  function submitName() {
    if (!naming || naming.name === '' || nameProblem) return;
    modes.addMode(naming.name, naming.kind);
    naming = null;
  }

  function addBundled(name: string) {
    addMenu = false;
    const table = modes.bundled.find((t) => t.name === name);
    if (table) modes.addMode(name, 'table', table);
  }

  function ask(kind: 'table' | 'dictionary') {
    addMenu = false;
    naming = { kind, name: '' };
  }

  // 辞書を指定しないモードと、.kdict を指定しないモードは、表のモードになれる（自動の確定と大文字の設定が効く）
  const hasOptions = (mode: EditMode) => !mode.files?.some((file) => file.path.toLowerCase().endsWith('.kdict'));
  const fileCount = (mode: EditMode) =>
    mode.files ? `辞書 ${mode.files.length} 件` : `${mode.lines.filter((l) => l.kind === 'row').length} 件`;

  async function remove(mode: EditMode) {
    // 表のファイルはモードそのもの。他のモードが使っている間は消せない
    const table = `special-characters/${mode.name}.tsv`;
    const user = modes.data.modes.find((m) => m !== mode && m.files?.some((file) => file.path === table));
    if (user) {
      ui.toast(`「${user.name}」がこの表を使っています`, 'error');
      return;
    }
    const own = !mode.files || mode.files.some((file) => file.path === table);
    const ok = await ui.confirm({
      title: 'モードを削除します',
      body: own ? `「${mode.name}」と、その表を削除します。` : `「${mode.name}」を削除します。`,
      okLabel: '削除',
      danger: true,
    });
    if (ok) modes.removeMode(mode);
  }

  async function focusReading(line: EditLine) {
    await tick();
    scroller?.querySelector<HTMLInputElement>(`[data-reading="${line.key}"]`)?.focus();
  }

  function addRow(mode: EditMode) {
    filter = '';
    void focusReading(modes.addRow(mode));
  }

  // Enter は次の行へ。最後の行では行を足す
  function nextRow(e: KeyboardEvent, mode: EditMode, line: EditLine) {
    if (e.key !== 'Enter' || e.isComposing) return;
    e.preventDefault();
    const rows = rowsOf(mode);
    const next = rows[rows.indexOf(line) + 1];
    if (next) void focusReading(next);
    else addRow(mode);
  }

  async function openExternal(mode: EditMode) {
    try {
      await api.modesOpen(mode.name);
    } catch (e) {
      ui.toast(errorText(e), 'error');
    }
  }

  const toOption = (value: boolean | null) => (value === null ? '' : value ? 'on' : 'off');
  const fromOption = (value: string) => (value === '' ? null : value === 'on');
</script>

<div class="page">
  <PanelBar>
    <h1 class="page-title">モード</h1>
    {#snippet actions()}
      <IconButton label="元に戻す (Ctrl+Z)" icon={Undo2} disabled={!modes.canUndo} onclick={() => modes.undo()} />
      <IconButton label="やり直す (Ctrl+Y)" icon={Redo2} disabled={!modes.canRedo} onclick={() => modes.redo()} />
      <Button icon={RotateCcw} disabled={!modes.dirty || modes.saving} onclick={() => modes.discard()}
        >変更を破棄</Button
      >
      <Button
        variant="primary"
        icon={Save}
        disabled={!modes.dirty || modes.problem !== null || modes.saving}
        onclick={save}>{modes.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  <div class="page-head">
    {#if modes.loaded}
      <div class="page-tools mode-defaults">
        <span class="mode-defaults-label">既定</span>
        <span class="mode-option">
          <Toggle
            label="候補が 1 つになったら確定"
            checked={modes.data.autoCommit}
            onchange={(autoCommit) => modes.setDefaults({ autoCommit })}
          />
          候補が 1 つになったら確定
        </span>
        <label class="mode-option">
          大文字と小文字
          <select
            class="select"
            value={modes.data.case}
            onchange={(e) => modes.setDefaults({ case: e.currentTarget.value as CaseRule })}
          >
            {#each CASES as [value, label] (value)}
              <option {value}>{label}</option>
            {/each}
          </select>
        </label>
      </div>
      <div class="page-tools">
        <TextInput class="filter" bind:value={filter} placeholder="絞り込み（読み・文字）" aria-label="絞り込み" />
        <div class="tools-spacer"></div>
        <div class="table-picker">
          <Button icon={Plus} onclick={() => (addMenu = !addMenu)}>モードを追加<ChevronDown size={14} /></Button>
          {#if addMenu}
            <Menu label="追加するモード" class="table-menu" onclose={() => (addMenu = false)}>
              <MenuItem onclick={() => ask('table')}>表</MenuItem>
              <MenuItem onclick={() => ask('dictionary')}>辞書を指定</MenuItem>
              {#each bundled as table (table.name)}
                <MenuItem onclick={() => addBundled(table.name)}>付属の表 {table.name}</MenuItem>
              {/each}
            </Menu>
          {/if}
        </div>
      </div>
    {/if}
    {#if modes.problem || modes.error || modes.external}
      <div class="page-notes">
        {#if modes.problem}
          <StatusLine kind="error">{modes.problem}</StatusLine>
        {:else if modes.error}
          <StatusLine kind="error">{modes.error}</StatusLine>
        {:else}
          <StatusLine kind="warn">
            ファイルが外で変更されました。編集中の変更があるため、読み込んでいません。
            <Button onclick={() => modes.discard()}>変更を破棄して再読み込み</Button>
          </StatusLine>
        {/if}
      </div>
    {/if}
  </div>

  {#if modes.loaded}
    <div class="page-body">
      <div class="mode-scroll scroll" bind:this={scroller}>
        {#if modes.data.modes.length === 0}
          <p class="page-empty">モードはありません。</p>
        {/if}
        {#each modes.data.modes as mode (mode.key)}
          {@const open = isOpen(mode)}
          {@const missing = modes.missingRows(mode)}
          {#if !filtering || open}
            <div class="mode-section">
              <div class="mode-heading">
                <button
                  class="mode-toggle"
                  onclick={() => modes.toggle(mode.name)}
                  aria-expanded={open}
                >
                  {#if open}<ChevronDown size={15} />{:else}<ChevronRight size={15} />{/if}
                  <span class="mode-name">{mode.name}</span>
                </button>
                <span class="mode-count">{fileCount(mode)}</span>
                <IconButton label={`「${mode.name}」を削除`} icon={Trash2} iconSize={15} onclick={() => remove(mode)} />
              </div>
              {#if open}
                <div class="mode-body" transition:visibleSlide={{ enabled: canSlide() }}>
                  <div class="mode-options">
                    {#if hasOptions(mode)}
                      <label class="mode-option">
                        候補が 1 つになったら確定
                        <select
                          class="select"
                          value={toOption(mode.autoCommit)}
                          onchange={(e) => modes.setOptions(mode, { autoCommit: fromOption(e.currentTarget.value) })}
                        >
                          <option value="">既定</option>
                          <option value="on">する</option>
                          <option value="off">しない</option>
                        </select>
                      </label>
                      <label class="mode-option">
                        大文字と小文字
                        <select
                          class="select"
                          value={mode.case ?? ''}
                          onchange={(e) =>
                            modes.setOptions(mode, { case: (e.currentTarget.value || null) as CaseRule | null })}
                        >
                          <option value="">既定</option>
                          {#each CASES as [value, label] (value)}
                            <option {value}>{label}</option>
                          {/each}
                        </select>
                      </label>
                    {/if}
                    {#if !mode.files}
                      <div class="tools-spacer"></div>
                      {#if missing.length > 0}
                        <Button icon={Plus} onclick={() => modes.addRows(mode, missing)}>付属の記号を追加</Button>
                      {/if}
                      <Button icon={FilePen} onclick={() => openExternal(mode)}>tsv を開く</Button>
                    {/if}
                  </div>
                  {#if mode.files}
                    {#each mode.files as file (file.key)}
                      <div class="mode-row mode-file">
                        <TextInput
                          value={file.path}
                          placeholder="dictionaries/medical.kdict"
                          aria-label="辞書"
                          oninput={(e) => modes.setFile(mode, file.key, e.currentTarget.value)}
                        />
                        <IconButton
                          label="この辞書を外す"
                          icon={Trash2}
                          iconSize={15}
                          onclick={() => modes.removeFile(mode, file.key)}
                        />
                      </div>
                    {/each}
                    <div class="mode-add">
                      <select
                        class="select"
                        aria-label="辞書を追加"
                        value=""
                        onchange={(e) => {
                          const path = e.currentTarget.value;
                          e.currentTarget.value = '';
                          modes.addFile(mode, path === '*' ? '' : path);
                        }}
                      >
                        <option value="" disabled>辞書を追加</option>
                        {#each modes.files.filter((path) => !mode.files?.some((f) => f.path === path)) as path (path)}
                          <option value={path}>{path}</option>
                        {/each}
                        <option value="*">パスを入力</option>
                      </select>
                    </div>
                  {:else}
                    <div class="mode-row mode-columns">
                      <span>読み</span>
                      <span>文字</span>
                      <span></span>
                    </div>
                    {#each rowsOf(mode) as line (line.key)}
                      <div class="mode-row">
                        <TextInput
                          value={line.reading}
                          aria-label="読み"
                          data-reading={line.key}
                          spellcheck="false"
                          oninput={(e) => modes.setRow(line, { reading: e.currentTarget.value })}
                          onkeydown={(e) => nextRow(e, mode, line)}
                        />
                        <TextInput
                          value={line.surface}
                          aria-label="文字"
                          spellcheck="false"
                          oninput={(e) => modes.setRow(line, { surface: e.currentTarget.value })}
                          onkeydown={(e) => nextRow(e, mode, line)}
                        />
                        <IconButton label="この行を削除" icon={Trash2} iconSize={15} onclick={() => modes.removeRow(mode, line)} />
                      </div>
                    {/each}
                    <div class="mode-add">
                      <Button icon={Plus} onclick={() => addRow(mode)}>行を追加</Button>
                    </div>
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

{#if naming}
  <Modal title="モードを追加" onclose={() => (naming = null)} width={380}>
    <form
      class="modal-form"
      onsubmit={(e) => {
        e.preventDefault();
        submitName();
      }}
    >
      <div class="field">
        <label class="field-label" for="mode-name">名前</label>
        <TextInput id="mode-name" bind:value={naming.name} spellcheck="false" />
      </div>
      {#if nameProblem}
        <StatusLine kind="error">{nameProblem}</StatusLine>
      {/if}
      <div class="modal-actions">
        <Button onclick={() => (naming = null)}>キャンセル</Button>
        <Button variant="primary" disabled={naming.name === '' || nameProblem !== null} onclick={submitName}>追加</Button>
      </div>
    </form>
  </Modal>
{/if}

<style>
  .mode-defaults {
    flex-wrap: wrap;
    column-gap: var(--space-7);
    padding-bottom: 0;
  }
  .mode-defaults-label {
    color: var(--text-muted);
    font-size: var(--fs-sm);
    font-weight: var(--fw-bold);
  }
  .mode-option {
    display: inline-flex;
    align-items: center;
    gap: var(--space-4);
    white-space: nowrap;
  }
  .mode-scroll {
    flex: 1;
    min-height: 0;
    padding-bottom: var(--space-6);
  }
  .mode-section {
    margin-top: var(--space-3);
  }
  .mode-body {
    overflow: hidden;
  }
  .mode-heading {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-5) 0;
  }
  .mode-toggle {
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
  .mode-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mode-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .mode-options {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-4) var(--space-6);
    margin: var(--space-2) var(--space-5);
  }
  .mode-options:empty {
    display: none;
  }
  .mode-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 30px;
    column-gap: var(--space-2);
    align-items: center;
    margin: var(--space-1) var(--space-5);
  }
  .mode-file {
    grid-template-columns: minmax(0, 1fr) 30px;
  }
  .mode-columns {
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .mode-add {
    margin: var(--space-2) var(--space-5);
  }
</style>
