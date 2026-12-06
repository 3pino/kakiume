<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Check from '@lucide/svelte/icons/check';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import Table2 from '@lucide/svelte/icons/table-2';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FilePen from '@lucide/svelte/icons/file-pen';
  import FolderPlus from '@lucide/svelte/icons/folder-plus';
  import Plus from '@lucide/svelte/icons/plus';
  import CornerDownRight from '@lucide/svelte/icons/corner-down-right';
  import Redo2 from '@lucide/svelte/icons/redo-2';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import Menu from '@3pino/ui-kit-web/Menu.svelte';
  import MenuItem from '@3pino/ui-kit-web/MenuItem.svelte';
  import SegmentedButton from '@3pino/ui-kit-web/SegmentedButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import { parseKeys, showToken } from '../lib/keys';
  import { romaji, titleOf, type Group, type Line, type ShiftMode } from '../lib/romaji.svelte';
  import { api, errorText } from '../lib/api';
  import { cellId, MEMO, move, rowsOf, step, titleRef, valueOf, type CellRef, type Direction, type Field } from '../lib/romajiGrid';
  import { ui } from '../lib/ui.svelte';
  import KeyCapture from './KeyCapture.svelte';

  let tableMenu = $state(false);
  const currentTable = $derived(romaji.tables.find((t) => t.current)?.name ?? '');
  const SHIFT_MODES: { value: ShiftMode; label: string }[] = [
    { value: '', label: '既定' },
    { value: 'ignore', label: 'ignore' },
    { value: 'fallback', label: 'fallback' },
    { value: 'strict', label: 'strict' },
  ];
  const SHIFT_HINT =
    '既定: Shift で出た文字をそのまま打つ / ignore: Shift を無視 / fallback: Shift>キー の規則を優先し、なければキーの規則 / strict: Shift>キー の規則だけ';

  /** 使う表を切り替える。編集中の変更は捨てることになるので、確かめる */
  async function chooseTable(name: string) {
    tableMenu = false;
    if (name === currentTable) return;
    if (romaji.dirty) {
      const ok = await ui.confirm({
        title: '表を切り替えます',
        body: '編集中の変更は保存されません。切り替えますか？',
        okLabel: '切り替える',
        danger: true,
      });
      if (!ok) return;
    }
    await romaji.select(name);
  }

  const filtering = $derived(romaji.filter.trim() !== '');
  const isClosed = (key: number) => !filtering && romaji.closed.has(key);

  // 保存の結果などの知らせは、アプリ内の通知（トースト）で見せる。保存の途中（再起動を待つ間）は出さない
  let toasted = '';
  $effect(() => {
    const text = romaji.notice;
    if (text === '') toasted = '';
    else if (!romaji.saving && text !== toasted) {
      toasted = text;
      ui.toast(text);
    }
  });

  // ---- グループの並べ替え: 見出しを押したまま縦に動かす（つまみは無い） ----
  // 動かしている間は全グループを閉じて（長い規則の列を越えなくてよいように）、離したところへ入れる。Esc でやめる
  type GroupDrag = {
    group: Group;
    /** 見出しの上端から、押した位置まで */
    grab: number;
    /** 閉じたあとの見出しの上端（画面の座標）と、そのときのスクロール。測るまで null */
    layout: { top: number; scroll: number } | null;
    y: number;
    /** 動かしているブロックの表示のずれ（px） */
    dy: number;
    /** 入れる位置（動かしたあとの番号） */
    to: number;
    closedBefore: Set<number>;
  };
  let drag = $state<GroupDrag | null>(null);
  let press: { group: Group; pointerId: number; x: number; y: number; el: HTMLElement } | null = null;
  let scroller: HTMLElement | undefined = $state();
  let dragTimer: ReturnType<typeof setInterval> | undefined;
  const DRAG_START = 6;
  const EDGE = 48;

  const draggedIndex = $derived(drag ? romaji.groups.findIndex((g) => g.key === drag!.group.key) : -1);
  /** 見出しのない先頭のグループより前には置けない */
  const firstSlot = $derived(romaji.groups[0]?.title === null ? 1 : 0);
  /** このブロックの前（あるいは後ろ）に入れるところか */
  function dropMark(index: number): 'before' | 'after' | null {
    if (!drag || drag.layout === null || index === draggedIndex) return null;
    const count = romaji.groups.length;
    const other = index > draggedIndex ? index - 1 : index;
    if (other === drag.to) return 'before';
    const lastOther = draggedIndex === count - 1 ? count - 2 : count - 1;
    return index === lastOther && drag.to === count - 1 ? 'after' : null;
  }

  function onHeadingDown(e: PointerEvent, group: Group) {
    if (e.button !== 0 || filtering || !group.title || drag) return;
    if ((e.target as Element).closest('[data-nodrag]')) return;
    press = { group, pointerId: e.pointerId, x: e.clientX, y: e.clientY, el: e.currentTarget as HTMLElement };
  }

  function onHeadingMove(e: PointerEvent) {
    if (drag) {
      drag.y = e.clientY;
      refreshDrag();
      return;
    }
    if (!press || e.pointerId !== press.pointerId) return;
    const dx = e.clientX - press.x;
    const dy = e.clientY - press.y;
    if (Math.hypot(dx, dy) < DRAG_START) return;
    // 横の動きは、入力欄の文字の選択
    if (Math.abs(dy) < Math.abs(dx)) {
      press = null;
      return;
    }
    void startDrag(e);
  }

  async function startDrag(e: PointerEvent) {
    const p = press;
    press = null;
    if (!p) return;
    const grab = p.y - p.el.getBoundingClientRect().top;
    try {
      p.el.setPointerCapture(p.pointerId);
    } catch {
      // 捕まえられないときは、見出しの外で離すと止まらないことがある
    }
    window.getSelection()?.removeAllRanges();
    const closedBefore = romaji.closed;
    const at = romaji.groups.findIndex((g) => g.key === p.group.key);
    romaji.closed = new Set(romaji.groups.map((g) => g.key));
    drag = { group: p.group, grab, layout: null, y: e.clientY, dy: 0, to: at, closedBefore };
    await tick();
    if (!drag) return;
    drag.layout = { top: p.el.getBoundingClientRect().top, scroll: scroller?.scrollTop ?? 0 };
    refreshDrag();
    dragTimer = setInterval(refreshDrag, 16);
  }

  /** 端に近いときはスクロールし、ブロックの表示位置と入れる位置を求め直す */
  function refreshDrag() {
    if (!drag || drag.layout === null || !scroller) return;
    const box = scroller.getBoundingClientRect();
    if (drag.y < box.top + EDGE) scroller.scrollTop -= 14;
    else if (drag.y > box.bottom - EDGE) scroller.scrollTop += 14;
    const top = drag.layout.top - (scroller.scrollTop - drag.layout.scroll);
    drag.dy = drag.y - drag.grab - top;
    const blocks = [...scroller.querySelectorAll<HTMLElement>(':scope > .tree-block')].filter((_, i) => i !== draggedIndex);
    const above = blocks.filter((b) => {
      const r = b.getBoundingClientRect();
      return (r.top + r.bottom) / 2 < drag!.y;
    }).length;
    drag.to = Math.max(firstSlot, above);
  }

  function finishDrag(apply: boolean) {
    clearInterval(dragTimer);
    dragTimer = undefined;
    press = null;
    const d = drag;
    if (!d) return;
    drag = null;
    romaji.closed = d.closedBefore;
    if (apply) romaji.moveGroup(d.group, d.to);
  }

  /** 「次の入力」を開いている行（行の印）。行全体で入力欄を見せる。空のままフォーカスが行を出たら閉じる */
  let openPending = $state.raw<Set<number>>(new Set());
  /** 次の入力を入力欄で見せる行（値がある、または開いた） */
  const pendingShown = (l: Line) => openPending.has(l.key) || l.pendings.some((p) => p !== '');

  // 画面に出ている場所（上から下、左から右）。メモ・グループの名前も含む。矢印キー・Tab・Enter はこの並びで動く
  const rows = $derived<CellRef[][]>([
    ...(romaji.hasMemo ? [[MEMO]] : []),
    ...romaji.groups.flatMap((group) => {
      const lines = romaji.visible(group);
      if (filtering && lines.length === 0) return [];
      return [
        ...(group.title ? [[titleRef(group.key)]] : []),
        ...(isClosed(group.key) ? [] : lines.flatMap((l) => rowsOf(l, pendingShown(l)))),
      ];
    }),
  ]);
  const lineOf = (key: number) => romaji.lines.find((l) => l.key === key);

  /** 選んでいるセルの印（`cellId`） */
  let active = $state<string | null>(null);
  /** キーを入力しているところ。`fresh`: 足したばかりの行・項目（何も入れずにやめると取り消す） */
  let capture = $state<{ line: Line; index: number; fresh: 'line' | 'item' | null } | null>(null);

  onMount(() => {
    void romaji.load();
    window.addEventListener('keydown', onKey);
    window.addEventListener('keydown', onIdleKey);
    window.addEventListener('focus', onFocus);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('keydown', onIdleKey);
      window.removeEventListener('focus', onFocus);
    };
  });

  // ウィンドウに戻ったとき、ファイルが外で変わっていれば取り込む
  const onFocus = () => void romaji.syncOutside();

  const refOf = (element: HTMLElement): CellRef => ({
    line: Number(element.dataset.line),
    field: element.dataset.field as Field,
    index: Number(element.dataset.index),
  });
  const cellElement = (id: string) => document.querySelector<HTMLElement>(`[data-cell="${id}"]`);
  /** 直前に選んでいた規則のセル（メモ・グループ名は含めない）。Tab でセルの並びに入るときの入口にする */
  let anchor = $state<string | null>(null);
  const isRuleCell = (c: CellRef): c is CellRef & { field: Field } => c.field !== 'memo' && c.field !== 'title';
  /** Tab で入れるセル（直前に選んでいたセル。なければ、最初のセル） */
  const current = $derived.by(() => {
    const cells = rows.flat().filter(isRuleCell);
    return cells.find((c) => cellId(c) === anchor) ? anchor : cells[0] ? cellId(cells[0]) : null;
  });
  const tabbable = (id: string) => (id === current ? 0 : -1);
  function mark(element: HTMLElement) {
    const id = element.dataset.cell;
    if (!id) return;
    active = id;
    if (element.dataset.field !== 'title' && element.dataset.field !== 'memo') anchor = id;
  }

  async function select(at: CellRef) {
    const id = cellId(at);
    active = id;
    if (isRuleCell(at)) anchor = id;
    await tick();
    const element = cellElement(id);
    element?.focus({ preventScroll: true });
    if (at.field === 'title' && element instanceof HTMLInputElement) element.select();
    element?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  // ---- 元に戻す・やり直す ----

  /** Ctrl+S（保存）、Ctrl+Z・Ctrl+Shift+Z・Ctrl+Y（メモやグループ名などの入力欄の中は、その欄の元に戻す） */
  function onKey(e: KeyboardEvent) {
    if (capture || !(e.ctrlKey || e.metaKey) || e.altKey) return;
    const k = e.key.toLowerCase();
    const target = e.target as HTMLElement;
    const cell = target.closest<HTMLElement>('[data-cell]');
    if (k === 's' && !e.shiftKey) {
      e.preventDefault();
      // 入力中の文字も保存に含める
      if (cell instanceof HTMLInputElement && isRuleCell(refOf(cell))) commit(cell);
      void saveNow();
      return;
    }
    if (k !== 'z' && k !== 'y') return;
    const ruleCell = cell !== null && isRuleCell(refOf(cell));
    if (!ruleCell && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
    e.preventDefault();
    const redo = k === 'y' || e.shiftKey;
    if (cell instanceof HTMLInputElement && ruleCell && !redo) {
      // 入力中の文字がセルの値と違うときは、まず、そのセルの入力を取り消す
      const at = refOf(cell) as CellRef & { field: Field };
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

  /** 保存。変更がないとき・保存できないときは何もしない。読み込んだあとファイルが外で変わっていれば、上書きしてよいか確かめる */
  async function saveNow() {
    if (romaji.saving || !romaji.dirty || romaji.problem !== null) return;
    if (await romaji.changedOutside()) {
      const ok = await ui.confirm({
        title: '外で変更されています',
        body: 'ファイルは、読み込んだあと別の場所で変更されました。保存すると、その変更を上書きします。',
        okLabel: '上書きして保存',
        danger: true,
      });
      if (!ok) return;
    }
    await romaji.save();
  }

  async function openFile() {
    try {
      await api.romajiOpen();
    } catch (e) {
      romaji.error = errorText(e);
    }
  }

  /** ページの何もないところを押したあと（フォーカスがボディーやボタンにあるとき）も、上下左右の矢印はスクロールではなく、セルを移る */
  function onIdleKey(e: KeyboardEvent) {
    if (capture || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    const direction = DIRECTIONS[e.key];
    if (!direction) return;
    const target = e.target as HTMLElement;
    if (target.closest('input, textarea, select, [contenteditable="true"], [role="dialog"], [role="menu"], [role="listbox"], [data-cell]')) return;
    const all = rows.flat();
    const here = all.find((c) => cellId(c) === active);
    const first = all.find(isRuleCell) ?? all[0];
    if (!first) return;
    e.preventDefault();
    void select(here ? move(rows, here, direction) : first);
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
    const at = refOf(input) as CellRef & { field: Field };
    const l = lineOf(at.line);
    if (!l) return;
    romaji.setCell(l, at.field, at.index, input.value);
    input.value = valueOf(l, at.field, at.index);
  }

  function onInputBlur(e: FocusEvent & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    commit(input);
    const at = refOf(input);
    // 次の入力を空のまま、同じ行の次の入力の外へ出たら、行を閉じる
    if (at.field === 'pendings' && openPending.has(at.line)) {
      const to = e.relatedTarget instanceof HTMLElement ? e.relatedTarget : null;
      if (to?.dataset.field === 'pendings' && Number(to.dataset.line) === at.line) return;
      const l = lineOf(at.line);
      if (l && l.pendings.every((p) => p === '')) {
        const next = new Set(openPending);
        next.delete(at.line);
        openPending = next;
      }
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

    // メモとグループの名前は普通の入力欄: 上下の矢印だけ、ここから出入りする（メモは、最初の行・最後の行で押したときだけ）
    if (!isRuleCell(at)) {
      const leaving =
        element instanceof HTMLTextAreaElement
          ? direction === 'up'
            ? !element.value.slice(0, element.selectionStart).includes('\n')
            : direction === 'down' && !element.value.slice(element.selectionEnd).includes('\n')
          : direction === 'up' || direction === 'down' || (e.key === 'Enter' && at.field === 'title');
      if (!leaving) return;
      e.preventDefault();
      void select(move(rows, at, direction ?? 'down'));
      return;
    }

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

  /** キーのセルは、キー入力のダイアログを開く */
  function begin(at: CellRef) {
    const l = lineOf(at.line);
    if (!l || at.field !== 'keys') return;
    active = cellId(at);
    capture = { line: l, index: at.index, fresh: null };
  }

  /** 行全体に「次の入力」の入力欄を出して、最初の欄へ移る */
  async function openPendings(l: Line) {
    openPending = new Set(openPending).add(l.key);
    await select({ line: l.key, field: 'pendings', index: 0 });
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

{#snippet lineView(l: Line)}
  {@const withPendings = pendingShown(l)}
  <div class="line-card">
    <div class="card-items">
      {#each l.keys as _, i}
        <div class="card-item">
          {@render keyCell(l, i)}
          {@render textCell(l, 'outputs', i)}
          {#if withPendings}{@render textCell(l, 'pendings', i)}{/if}
        </div>
      {/each}
      <div class="card-side">
        <IconButton label="項目を足す" icon={Plus} iconSize={15} onclick={() => addItem(l)} />
        {#if !withPendings}
          <IconButton label="次の入力を足す" icon={CornerDownRight} iconSize={15} onclick={() => void openPendings(l)} />
        {/if}
      </div>
    </div>
  </div>
{/snippet}

{#snippet groupView(group: Group, index: number)}
  {#if !filtering || romaji.visible(group).length > 0}
    {@const closed = isClosed(group.key)}
    {@const dropAt = dropMark(index)}
    <div
      class="tree-block"
      class:tree-block-dragging={drag?.group.key === group.key}
      class:drop-before={dropAt === 'before'}
      class:drop-after={dropAt === 'after'}
      style:transform={drag?.group.key === group.key && drag.layout ? `translateY(${drag.dy}px)` : undefined}
    >
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="tree-heading"
        data-title={group.title?.key}
        onpointerdown={(e) => onHeadingDown(e, group)}
        onpointermove={onHeadingMove}
        onpointerup={() => finishDrag(true)}
        onpointercancel={() => finishDrag(false)}
      >
        <button class="tree-toggle" onclick={() => romaji.toggle(group.key)} aria-expanded={!closed} aria-label={closed ? '開く' : '閉じる'}>
          {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
        </button>
        {#if group.title}
          {@const title = group.title}
          <input
            class="tree-title"
            data-cell={cellId(titleRef(group.key))}
            data-line={group.key}
            data-field="title"
            data-index="0"
            value={titleOf(title)}
            oninput={(e) => romaji.setTitle(title, e.currentTarget.value)} placeholder="グループの名前" aria-label="グループの名前" />
        {:else}
          <span class="tree-title tree-title-fixed tree-untitled">（グループ名なし）</span>
        {/if}
        <span class="tree-count">{group.items.reduce((n, l) => n + l.keys.length, 0)} 規則</span>
        <span class="tree-actions" data-nodrag>
          <IconButton label="このグループに規則を追加" icon={Plus} iconSize={15} onclick={() => addRule(group)} />
          <IconButton label="このグループを削除" icon={Trash2} iconSize={15} onclick={() => removeGroup(group)} />
        </span>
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

<svelte:window
  onkeydowncapture={(e) => {
    if (drag && e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      finishDrag(false);
    }
  }}
/>

<div class="page">
  <PanelBar>
    <h1 class="page-title">ローマ字表{#if romaji.loaded && !romaji.disabled}<span class="count">{romaji.ruleCount} 規則</span>{/if}</h1>
    {#snippet actions()}
      <IconButton label="元に戻す（Ctrl+Z）" icon={Undo2} iconSize={16} disabled={!romaji.canUndo} onclick={undoEdit} />
      <IconButton label="やり直す（Ctrl+Shift+Z）" icon={Redo2} iconSize={16} disabled={!romaji.canRedo} onclick={redoEdit} />
      <Button icon={FilePen} onclick={openFile}>tsv を開く</Button>
      <Button icon={RotateCcw} disabled={!romaji.dirty || romaji.saving} onclick={() => romaji.discard()}>変更を破棄</Button>
      <Button variant="primary" icon={Save} disabled={!romaji.dirty || romaji.problem !== null || romaji.saving} onclick={saveNow}
        >{romaji.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  {#if romaji.disabled}
    <div class="page-notes">
      <p class="empty">settings.jsonc に "romaji": "romaji.tsv" の指定がありません（docs/romaji.md）。</p>
    </div>
  {:else}
    <!-- スクロールしない上の部分だけに色を付ける（規則のカードはページの地の上に置く） -->
    <div class="page-head">
      <div class="page-tools">
        <TextInput class="filter" bind:value={romaji.filter} placeholder="絞り込み" aria-label="絞り込み" />
        <Button icon={FolderPlus} onclick={addGroup}>グループを追加</Button>
        <span class="tools-spacer"></span>
        <div class="table-picker">
          <Button icon={Table2} disabled={romaji.saving} onclick={() => (tableMenu = !tableMenu)}
            >{currentTable || '表'}<ChevronDown size={14} /></Button
          >
          {#if tableMenu}
            <Menu label="使う文字変換表" class="table-menu" onclose={() => (tableMenu = false)}>
              {#each romaji.tables as table (table.name)}
                <MenuItem icon={table.current ? Check : undefined} onclick={() => void chooseTable(table.name)}>{table.name}</MenuItem>
              {/each}
            </Menu>
          {/if}
        </div>
      </div>
      {#if romaji.problem || romaji.error || romaji.external}
        <div class="page-notes">
          {#if romaji.problem}
            <StatusLine kind="error">{romaji.problem}</StatusLine>
          {:else if romaji.error}
            <StatusLine kind="error">{romaji.error}</StatusLine>
          {:else}
            <StatusLine kind="warn">
              ファイルが外で変更されました。編集中の変更があるため、読み込んでいません。
              <Button onclick={() => romaji.discard()}>変更を捨てて読み直す</Button>
            </StatusLine>
          {/if}
        </div>
      {/if}
    </div>
    <div class="page-body">
      <div class="tree">
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div
          class="tree-scroll scroll"
          bind:this={scroller}
          role="grid"
          tabindex="-1"
          aria-label="ローマ字表"
          onkeydown={onGridKey}
          onfocusin={(e) => {
            const cell = (e.target as HTMLElement).closest<HTMLElement>('[data-cell]');
            if (cell) mark(cell);
          }}
        >
          {#if romaji.hasMemo}
            <textarea
              class="memo"
              data-cell={cellId(MEMO)}
              data-line="0"
              data-field="memo"
              data-index="0"
              rows={Math.min(8, Math.max(2, romaji.memo.split('\n').length))}
              bind:value={romaji.memo}
              placeholder="メモ"
              aria-label="メモ"
            ></textarea>
          {/if}
          <div class="tree-options">
            <span class="tools-label" title={SHIFT_HINT}>Shift</span>
            <SegmentedButton
              options={SHIFT_MODES}
              value={romaji.shiftMode}
              label="Shift の扱い"
              onchange={(mode) => (romaji.shiftMode = mode)}
            />
          </div>
          {#each romaji.groups as group, index (group.key)}
            {@render groupView(group, index)}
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
  .tools-spacer {
    flex: 1;
  }
  .tools-label {
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .table-picker {
    position: relative;
  }
  .table-picker :global(.table-menu) {
    position: absolute;
    top: 100%;
    right: 0;
    margin-top: 6px;
  }
  .tree {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .tree-scroll {
    flex: 1;
    min-height: 0;
    padding-bottom: var(--space-4);
  }
  .tree-options {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-5) 0;
  }
  .tree-actions {
    display: contents;
  }
  .tree-heading {
    cursor: grab;
    touch-action: pan-x;
  }
  .tree-block-dragging {
    position: relative;
    z-index: 2;
    background: var(--surface);
    border-radius: var(--radius);
    box-shadow: var(--shadow);
    opacity: 0.95;
  }
  .tree-block-dragging .tree-heading {
    cursor: grabbing;
  }
  .drop-before {
    box-shadow: inset 0 2px 0 var(--accent);
  }
  .drop-after {
    box-shadow: inset 0 -2px 0 var(--accent);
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
  /* 行の右のボタン: 項目を足す、その下に次の入力を足す */
  .card-side {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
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
