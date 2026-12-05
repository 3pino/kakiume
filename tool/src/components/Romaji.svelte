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
  import { ui } from '../lib/ui.svelte';
  import KeyCapture from './KeyCapture.svelte';

  const ROOT = -2;
  const filtering = $derived(romaji.filter.trim() !== '');
  // 複数の規則を 1 行で書いたもの（s(a, i, u, e, o) など）を開いているか
  const opened = (l: Line) => l.open || filtering;
  const isClosed = (key: number) => !filtering && romaji.closed.has(key);

  /** キーを入力しているところ（行と、その行の何番目の規則か） */
  let capture = $state<{ line: Line; at: number } | null>(null);

  onMount(() => void romaji.load());

  async function reveal(selector: string) {
    await tick();
    const target = document.querySelector<HTMLElement>(selector);
    target?.scrollIntoView({ block: 'nearest' });
    return target;
  }

  async function addRule(group: Group) {
    if (isClosed(group.key)) romaji.toggle(group.key);
    const line = romaji.addRule(group);
    capture = { line, at: 0 };
    await reveal(`[data-line="${line.key}"]`);
  }

  async function addGroup() {
    const title = romaji.addGroup();
    (await reveal(`[data-title="${title.key}"]`))?.querySelector('input')?.select();
  }

  async function removeGroup(group: Group) {
    if (group.items.length > 0) {
      const count = group.items.reduce((n, l) => n + l.rules.length, 0);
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
    capture.line.rules[capture.at].key = text;
    romaji.touch(capture.line);
    capture = null;
  }

  function cancelKey() {
    if (!capture) return;
    const { line, at } = capture;
    const rule = line.rules[at];
    // 足したばかりで何も入れていない規則は、取り消すと消える
    if (line.edited && line.text === '' && !rule.key && !rule.output && !rule.pending && !rule.options) romaji.removeRule(line, at);
    capture = null;
  }
</script>

{#snippet keyCell(l: Line, at: number)}
  {@const r = l.rules[at]}
  {@const keys = parseKeys(r.key)}
  <button type="button" class="key-cell" title="押して、キーを入力する" aria-label={`キー: ${r.key || '未設定'}`} onclick={() => (capture = { line: l, at })}>
    {#if r.key === ''}
      <span class="key-none">キーを設定…</span>
    {:else if keys}
      {#each keys.tokens as token, i}
        {#if i > 0 && keys.seps[i - 1] !== ''}<span class="key-sep">{keys.seps[i - 1]}</span>{/if}
        <kbd class="kbd key-chip">{showToken(token, romaji.names)}</kbd>
      {/each}
    {:else}
      <kbd class="kbd key-chip key-unknown" title="読めないキー列">{r.key}</kbd>
    {/if}
  </button>
{/snippet}

{#snippet rule(l: Line, at: number)}
  {@const r = l.rules[at]}
  <div class="tree-row tree-columns" data-line={at === 0 ? l.key : undefined}>
    {@render keyCell(l, at)}
    <input class="input" bind:value={r.output} oninput={() => romaji.touch(l)} aria-label="出力" />
    <input class="input" bind:value={r.pending} oninput={() => romaji.touch(l)} aria-label="残す入力" />
    <input class="input" bind:value={r.options} oninput={() => romaji.touch(l)} aria-label="オプション" />
    <IconButton label="この規則を削除" icon={X} iconSize={15} onclick={() => romaji.removeRule(l, at)} />
  </div>
{/snippet}

{#snippet items(group: Group)}
  {#each romaji.visible(group) as l (l.key)}
    {#if l.rules.length === 1}
      {@render rule(l, 0)}
    {:else}
      <div class="tree-group" data-line={l.key}>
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
{/snippet}

{#snippet groupView(group: Group, editable: boolean)}
  {#if !filtering || romaji.visible(group).length > 0}
    {@const closed = isClosed(group.key)}
    <div class="tree-block">
      <div class="tree-heading" data-title={group.title?.key}>
        <button class="tree-toggle" onclick={() => romaji.toggle(group.key)} aria-expanded={!closed} aria-label={closed ? '開く' : '閉じる'}>
          {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
        </button>
        {#if group.title && editable}
          {@const title = group.title}
          <input class="tree-title" value={titleOf(title)} oninput={(e) => romaji.setTitle(title, e.currentTarget.value)} placeholder="グループの名前" aria-label="グループの名前" />
        {:else if group.title}
          <span class="tree-title tree-title-fixed selectable">{titleOf(group.title)}</span>
        {:else}
          <span class="tree-title tree-title-fixed tree-untitled">（グループ名なし）</span>
        {/if}
        <span class="tree-count">{group.items.reduce((n, l) => n + l.rules.length, 0)} 規則</span>
        {#if editable}
          <IconButton label="このグループに規則を追加" icon={Plus} iconSize={15} onclick={() => addRule(group)} />
          <IconButton label="このグループを削除" icon={Trash2} iconSize={15} onclick={() => removeGroup(group)} />
        {/if}
      </div>
      {#if !closed}
        {#each group.notes as note (note.key)}
          <div class="tree-comment selectable">{titleOf(note)}</div>
        {/each}
        {@render items(group)}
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
          {romaji.notice || '複数の規則を 1 行にまとめた行は、開いて編集すると、1 規則ずつの行に書き直して保存します。'}
        </StatusLine>
      {/if}
    </div>
    <div class="page-body">
      <div class="tree">
        <div class="table-head tree-columns"><span>キー</span><span>出力</span><span>残す入力</span><span>オプション</span><span></span></div>
        <div class="tree-scroll">
          {#each romaji.preamble as group (group.key)}
            {@render groupView(group, false)}
          {/each}
          {#if romaji.headingAt >= 0}
            <div class="tree-root">
              <button class="tree-toggle" onclick={() => romaji.toggle(ROOT)} aria-expanded={!isClosed(ROOT)}>
                {#if isClosed(ROOT)}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
                <span class="tree-name">[romaji]</span>
              </button>
            </div>
          {/if}
          {#if romaji.headingAt < 0 || !isClosed(ROOT)}
            <div class:tree-body={romaji.headingAt >= 0}>
              {#each romaji.groups as group (group.key)}
                {@render groupView(group, true)}
              {/each}
            </div>
          {/if}
          {#if romaji.loaded && romaji.ruleCount === 0}
            <p class="empty">規則はまだありません。</p>
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>

{#if capture}
  {#key capture.line.key + ':' + capture.at}
    <KeyCapture value={capture.line.rules[capture.at].key} names={romaji.names} onsave={saveKey} oncancel={cancelKey} />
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
  .tree-root {
    padding: var(--space-2) var(--space-5) 0;
    border-top: 1px solid var(--border);
  }
  .tree-root:first-child {
    border-top: none;
  }
  .tree-body {
    margin-left: var(--space-5);
    border-left: 2px solid var(--border);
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
  .tree-name {
    font-weight: var(--fw-bold);
  }
  .tree-comment {
    padding: 0 var(--space-5) var(--space-1) calc(var(--space-5) + 22px);
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: pre-wrap;
  }
  .tree-group-head {
    width: 100%;
    padding: var(--space-2) var(--space-5);
  }
  .tree-source {
    font-family: var(--mono);
  }
  .tree-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .tree-children {
    margin-left: var(--space-6);
    border-left: 2px solid var(--border);
  }
  .key-cell {
    display: flex;
    align-items: center;
    flex-wrap: nowrap;
    gap: var(--space-2);
    height: 30px;
    padding: 0 var(--space-3);
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: inherit;
    font: inherit;
    cursor: pointer;
    text-align: left;
  }
  .key-cell:hover,
  .key-cell:focus-visible {
    border-color: var(--accent);
    outline: none;
  }
  .key-chip {
    padding: 0 var(--space-3);
  }
  .key-sep {
    color: var(--accent);
    font-weight: var(--fw-bold);
  }
  .key-none {
    color: var(--text-muted);
  }
  .key-unknown {
    color: var(--danger, #e5484d);
  }
</style>
