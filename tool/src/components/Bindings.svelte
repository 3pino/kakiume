<script lang="ts">
  import { onMount } from 'svelte';
  import { visibleSlide } from '../lib/slide';
  import { tooltip } from '@3pino/ui-kit-web/tooltip';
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
  import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import Menu from '@3pino/ui-kit-web/Menu.svelte';
  import MenuItem from '@3pino/ui-kit-web/MenuItem.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { api, errorText, type BindingContext } from '../lib/api';
  import { bindings, type BindingLine } from '../lib/bindings.svelte';
  import { commandLabel, CONTEXTS, isRow, knownCommand } from '../lib/bindings';
  import { formatKeys, parseKeys, shadowedBy, showToken } from '../lib/keys';
  import { loadStart } from '../lib/start.svelte';
  import { ui } from '../lib/ui.svelte';
  import KeyCapture from './KeyCapture.svelte';

  let tableMenu = $state(false);
  const currentTable = $derived(bindings.tables.find((t) => t.current)?.name ?? '');

  /** 動かない割り当ての警告（この版にないコマンド、または並びの先頭と同じ割り当てが同じ context にある） */
  function warningOf(line: BindingLine): string | null {
    if (bindings.commands.length > 0 && !knownCommand(line.command, bindings.commands)) {
      return `${formatKeys(line.keys, bindings.names)} は、コマンド ${line.command} がないため動きません`;
    }
    const all = bindings.lines.filter((l) => isRow(l) && l.context === line.context).map((l) => l.keys);
    const short = shadowedBy(all, line.keys);
    if (short === null) return null;
    return `${formatKeys(line.keys, bindings.names)} は、${formatKeys(short, bindings.names)} があるため動きません`;
  }

  const filtering = $derived(bindings.filter.trim() !== '');
  const isClosed = (context: BindingContext) => !filtering && bindings.closed.has(context);
  const canSlide = () =>
    !(typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches);

  /** キーを押して入力しているところ（新しく足した行は、キーが空のまま閉じたら取り除く） */
  let capture = $state<{ line: BindingLine; added: boolean } | null>(null);

  function saveKey(text: string) {
    if (!capture) return;
    bindings.setKeys(capture.line, text);
    capture = null;
  }

  function cancelKey() {
    if (capture?.added && capture.line.keys === '') bindings.removeRow(capture.line);
    capture = null;
  }

  function addRow(context: BindingContext) {
    capture = { line: bindings.addRow(context), added: true };
  }

  $effect(() => {
    const text = bindings.notice;
    if (text !== '' && !bindings.saving) {
      bindings.notice = '';
      ui.toast(text);
    }
  });

  onMount(() => {
    void bindings.open();
    const onFocus = () => void bindings.syncOutside();
    const onKeyDown = (e: KeyboardEvent) => {
      if (capture) return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        const key = e.key.toLowerCase();
        if (key === 's') {
          e.preventDefault();
          if (bindings.dirty && bindings.problem === null && !bindings.saving) void save();
          return;
        }
        const active = document.activeElement;
        const inInput =
          active instanceof HTMLInputElement ||
          active instanceof HTMLTextAreaElement ||
          active instanceof HTMLSelectElement;
        if (!inInput && key === 'z' && !e.shiftKey) {
          e.preventDefault();
          bindings.undo();
        } else if (!inInput && (key === 'y' || (key === 'z' && e.shiftKey))) {
          e.preventDefault();
          bindings.redo();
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
    if (await bindings.changedOutside()) {
      const ok = await ui.confirm({
        title: 'ファイルが外で変更されています',
        body: '他のアプリで変更された内容を上書きします。保存しますか？',
        okLabel: '上書きして保存',
        danger: true,
      });
      if (!ok) return;
    }
    if (!(await bindings.save())) return;
    for (const line of bindings.lines) {
      const warning = isRow(line) ? warningOf(line) : null;
      if (warning !== null) ui.toast(warning);
    }
  }

  async function enable() {
    if (await bindings.enable()) await loadStart();
  }

  async function chooseTable(name: string) {
    tableMenu = false;
    if (name === currentTable) return;
    if (bindings.dirty) {
      const ok = await ui.confirm({
        title: 'ファイルを切り替えます',
        body: '編集中の変更は保存されません。切り替えますか？',
        okLabel: '切り替える',
        danger: true,
      });
      if (!ok) return;
    }
    if (await bindings.select(name)) await loadStart();
  }

  async function resetToDefault() {
    const ok = await ui.confirm({
      title: '標準の割り当てに戻します',
      body: '編集中の割り当てを標準の内容で置き換えます（保存するまでファイルは変わりません）。',
      okLabel: '標準に戻す',
      danger: true,
    });
    if (!ok) return;
    await bindings.resetToDefault();
  }

  async function openExternal() {
    try {
      await api.bindingsOpen();
    } catch (e) {
      ui.toast(errorText(e), 'error');
    }
  }

  const commandNames = (line: BindingLine): string[] =>
    bindings.commands.includes(line.command) ? bindings.commands : [line.command, ...bindings.commands];
</script>

<div class="page">
  <PanelBar>
    <h1 class="page-title">キー割り当て</h1>
    {#snippet actions()}
      {#if !bindings.disabled}
        <IconButton
          label="元に戻す (Ctrl+Z)"
          icon={Undo2}
          disabled={!bindings.canUndo}
          onclick={() => bindings.undo()}
        />
        <IconButton
          label="やり直す (Ctrl+Y)"
          icon={Redo2}
          disabled={!bindings.canRedo}
          onclick={() => bindings.redo()}
        />
        <Button icon={FilePen} onclick={openExternal}>tsv を開く</Button>
        <Button icon={RotateCcw} disabled={!bindings.dirty || bindings.saving} onclick={() => bindings.discard()}
          >変更を破棄</Button
        >
        <Button
          variant="primary"
          icon={Save}
          disabled={!bindings.dirty || bindings.problem !== null || bindings.saving}
          onclick={save}>{bindings.dirty ? '保存 *' : '保存'}</Button
        >
      {/if}
    {/snippet}
  </PanelBar>

  {#if bindings.disabled}
    <div class="page-notes bind-disabled">
      <p class="page-empty">
        いまは標準の割り当てを使っています（settings.jsonc に bindings の指定がありません）。自分の割り当てにするには、標準の割り当てから bindings.tsv を作って、編集できるようにします。
      </p>
      <div class="bind-disabled-action">
        <Button variant="primary" disabled={bindings.saving} onclick={enable}>割り当てを編集する</Button>
      </div>
    </div>
  {/if}

  {#if bindings.loaded}
    <div class="page-head">
      <div class="page-tools">
        <TextInput
          class="filter"
          bind:value={bindings.filter}
          placeholder="絞り込み（キー・コマンド）"
          aria-label="絞り込み"
        />
        {#if !bindings.disabled}
          <Button icon={RotateCcw} onclick={resetToDefault}>標準に戻す</Button>
        {/if}
        <div class="tools-spacer"></div>
        {#if !bindings.disabled}
          <div class="table-picker">
            <Button icon={Table2} disabled={bindings.saving} onclick={() => (tableMenu = !tableMenu)}
              >{currentTable || 'ファイル'}<ChevronDown size={14} /></Button
            >
            {#if tableMenu}
              <Menu label="使う割り当てのファイル" class="table-menu" onclose={() => (tableMenu = false)}>
                {#each bindings.tables as table (table.name)}
                  <MenuItem icon={table.current ? Check : undefined} onclick={() => void chooseTable(table.name)}>{table.name}</MenuItem>
                {/each}
              </Menu>
            {/if}
          </div>
        {/if}
      </div>
      {#if bindings.problem || bindings.error || bindings.external}
        <div class="page-notes">
          {#if bindings.problem}
            <StatusLine kind="error">{bindings.problem}</StatusLine>
          {:else if bindings.error}
            <StatusLine kind="error">{bindings.error}</StatusLine>
          {:else}
            <StatusLine kind="warn">
              ファイルが外で変更されました。編集中の変更があるため、読み込んでいません。
              <Button onclick={() => bindings.discard()}>変更を破棄して再読み込み</Button>
            </StatusLine>
          {/if}
        </div>
      {/if}
    </div>

    <div class="page-body">
      <div class="bind-scroll scroll">
        {#each CONTEXTS as ctx (ctx.id)}
          {@const closed = isClosed(ctx.id)}
          {@const rows = bindings.rowsOf(ctx.id)}
          {#if !filtering || rows.length > 0}
            <div class="bind-section">
              <div class="bind-heading">
                <button
                  class="bind-toggle"
                  onclick={() => bindings.toggle(ctx.id)}
                  aria-expanded={!closed}
                  aria-label={closed ? '開く' : '閉じる'}
                >
                  {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
                  <span class="bind-title">{ctx.title}</span>
                </button>
                <span class="bind-count">{bindings.countOf(ctx.id)} 件</span>
                {#if !bindings.disabled}
                  <Button icon={Plus} onclick={() => addRow(ctx.id)}>割り当てを追加</Button>
                {/if}
              </div>
              {#if !closed}
                <div class="bind-body" transition:visibleSlide={{ enabled: canSlide() }}>
                  <p class="bind-hint">{ctx.hint}</p>
                  {#each rows as line (line.key)}
                    {@const parsed = parseKeys(line.keys)}
                    <div class="bind-row">
                      <!-- svelte-ignore a11y_click_events_have_key_events -->
                      <div
                        class="bind-keys"
                        role="button"
                        tabindex={bindings.disabled ? -1 : 0}
                        aria-label={`キー: ${line.keys || '未設定'}`}
                        {@attach tooltip(bindings.disabled ? undefined : 'クリックまたは Enter でキーを入力')}
                        onclick={() => !bindings.disabled && (capture = { line, added: false })}
                        onkeydown={(e) => {
                          if (bindings.disabled || (e.key !== 'Enter' && e.key !== ' ')) return;
                          e.preventDefault();
                          capture = { line, added: false };
                        }}
                      >
                        {#if line.keys === ''}
                          <span class="bind-hint-cell">キー…</span>
                        {:else if parsed}
                          {#each parsed.tokens as token, i}
                            {#if i > 0 && parsed.seps[i - 1] !== ''}<span class="key-sep">{parsed.seps[i - 1]}</span>
                            {:else if i > 0}<span class="key-next">→</span>{/if}
                            <kbd class="kbd key-chip">{showToken(token, bindings.names)}</kbd>
                          {/each}
                        {:else}
                          <kbd class="kbd key-chip key-unknown" {@attach tooltip('読めないキー列')}>{line.keys}</kbd>
                        {/if}
                      </div>
                      <select
                        class="select bind-command"
                        value={line.command}
                        aria-label="コマンド"
                        disabled={bindings.disabled}
                        onchange={(e) => bindings.setCommand(line, e.currentTarget.value)}
                      >
                        {#each commandNames(line) as name (name)}
                          <option value={name}>{commandLabel(name)}</option>
                        {/each}
                      </select>
                      {#if !bindings.disabled}
                        <IconButton
                          label="この割り当てを削除"
                          icon={Trash2}
                          iconSize={15}
                          onclick={() => bindings.removeRow(line)}
                        />
                      {:else}
                        <span></span>
                      {/if}
                    </div>
                    {@const warning = warningOf(line)}
                    {#if warning !== null}
                      <StatusLine kind="warn" icon={TriangleAlert} class="bind-warning">{warning}</StatusLine>
                    {/if}
                  {/each}
                  {#if rows.length === 0}
                    <p class="bind-empty">割り当てはまだありません。</p>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}
        {/each}
        <p class="bind-note">
          キーのあいだの <code>+</code> は順不同の同時押し、<code>&gt;</code> はこの順に押す、<code>→</code> は続けて押す印です。同じ context に同じキーは 2 つ割り当てられません。割り当てに無いキーは、ローマ字表とキー制御スクリプトが扱います。
        </p>
      </div>
    </div>
  {/if}
</div>

{#if capture}
  {#key capture.line.key}
    <KeyCapture names={bindings.names} onsave={saveKey} oncancel={cancelKey} />
  {/key}
{/if}

<style>
  .bind-disabled {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding-top: var(--space-4);
  }
  .bind-disabled-action {
    margin-top: var(--space-2);
  }
  .bind-scroll {
    flex: 1;
    min-height: 0;
    padding-bottom: var(--space-6);
  }
  .bind-section {
    margin-top: var(--space-3);
  }
  .bind-body {
    overflow: hidden;
  }
  .bind-heading {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-5) 0;
  }
  .bind-toggle {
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
  .bind-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .bind-hint,
  .bind-empty,
  .bind-note {
    margin: var(--space-1) var(--space-5) var(--space-2);
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .bind-note {
    margin-top: var(--space-5);
  }
  .bind-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 30px;
    column-gap: var(--space-2);
    align-items: center;
    margin: 0 var(--space-5);
  }
  .bind-keys {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 30px;
    min-width: 0;
    padding: 0 var(--space-3);
    overflow: hidden;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    cursor: default;
    white-space: nowrap;
  }
  .bind-keys:hover {
    border-color: var(--border);
  }
  .bind-keys:focus {
    border-color: var(--accent);
    outline: none;
    background: var(--surface-2);
  }
  .bind-hint-cell {
    color: var(--text-muted);
    opacity: 0.6;
  }
  .key-chip {
    padding: 0 var(--space-3);
  }
  .key-next {
    color: var(--text-muted);
  }
  .key-sep {
    color: var(--accent);
    font-weight: var(--fw-bold);
  }
  :global(.bind-warning) {
    margin: 0 var(--space-5) var(--space-2);
  }
  .key-unknown {
    color: var(--danger, #e5484d);
  }
  .bind-command {
    height: 28px;
    padding-left: var(--space-2);
    padding-right: 26px;
    border-color: transparent;
    background-color: transparent;
    background-position:
      calc(100% - 14px) 50%,
      calc(100% - 9px) 50%;
  }
  .bind-command:hover:not(:disabled) {
    border-color: var(--border);
  }
  .bind-command:disabled {
    color: inherit;
    opacity: 1;
  }
  .bind-command:focus {
    border-color: var(--border-focus);
    background-color: var(--field-focus-bg);
  }
  :global(.bind-row .icon-btn) {
    width: 26px;
    height: 26px;
  }
</style>
