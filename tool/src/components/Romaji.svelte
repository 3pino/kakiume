<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import { visibleSlide } from '../lib/slide';
  import Check from '@lucide/svelte/icons/check';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import Table2 from '@lucide/svelte/icons/table-2';
  import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FilePen from '@lucide/svelte/icons/file-pen';
  import FolderPlus from '@lucide/svelte/icons/folder-plus';
  import Plus from '@lucide/svelte/icons/plus';
  import CornerDownRight from '@lucide/svelte/icons/corner-down-right';
  import Pin from '@lucide/svelte/icons/pin';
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
  import { finalPositions } from '@3pino/ui-kit-web/sortable';
  import { formatRuleKeys, parseKeys, showToken } from '../lib/keys';
  import { END_GROUP, romaji, titleOf, type Group, type Line, type ShiftMode, type Unused } from '../lib/romaji.svelte';
  import { api, errorText } from '../lib/api';
  import {
    ADD_GROUP,
    addConfirmedRef,
    addItemRef,
    addPendingRef,
    addRuleRef,
    cellId,
    MEMO,
    move,
    rowsOf,
    step,
    titleRef,
    valueOf,
    type CellField,
    type CellRef,
    type Direction,
    type Field,
  } from '../lib/romajiGrid';
  import { ui } from '../lib/ui.svelte';
  import KeyCapture from './KeyCapture.svelte';

  let tableMenu = $state(false);
  const CELL_NAMES = { confirmed: '確定文字', readings: '読み', outputs: '出力', pendings: '次の入力' };
  const currentTable = $derived(romaji.tables.find((t) => t.current)?.name ?? '');
  const SHIFT_MODES: { value: ShiftMode; label: string }[] = [
    { value: '', label: '既定' },
    { value: 'ignore', label: 'ignore' },
    { value: 'fallback', label: 'fallback' },
    { value: 'strict', label: 'strict' },
  ];
  const SHIFT_HINT =
    '既定: Shift で出た文字をそのまま打つ / ignore: Shift を無視 / fallback: Shift>キー の規則を優先し、なければキーの規則 / strict: Shift>キー の規則のみ';

  /** 使う表を切り替える。編集中の変更は捨てることになるので、確認する */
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

  /** 打っても使われない規則の警告 */
  function unusedWarning({ by, keys }: Unused): string {
    const shown = (key: string) => formatRuleKeys(key, romaji.names);
    return `${keys.map(shown).join('・')} は、${shown(by)} があるため使われません`;
  }

  const filtering = $derived(romaji.filter.trim() !== '');
  const isClosed = (key: number) => !filtering && romaji.closed.has(key);
  const endLines = $derived(romaji.visible(romaji.end));
  const endShown = $derived(!filtering || endLines.length > 0);
  const reducedMotion = () =>
    typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
  const canSlide = () => !drag && !reducedMotion();

  // 保存の結果などは、アプリ内の通知（トースト）で表示する。保存の途中は出さず、タブ切り替えで再表示しないよう消費時に消す
  $effect(() => {
    const text = romaji.notice;
    if (text !== '' && !romaji.saving) {
      romaji.notice = '';
      ui.toast(text);
    }
  });

  // ---- グループと行の並べ替え: 押したまま縦に動かす（つまみは無い） ----
  // グループは動かしている間すべて閉じ、周りのグループが滑って空きを作る。Esc でやめる
  type BlockSpan = { top: number; bottom: number };
  type GroupDrag = {
    group: Group;
    /** 見出しの上端から、押した位置まで */
    grab: number;
    /** 閉じたあとの見出しの上端（画面の座標）・スクロール・各グループの高さ位置 */
    layout: { top: number; scroll: number; blocks: BlockSpan[] } | null;
    y: number;
    /** 動かしているブロックの表示のずれ（px） */
    dy: number;
    /** 入れる位置（動かしたあとの番号） */
    to: number;
    closedBefore: Set<number>;
  };
  let drag = $state<GroupDrag | null>(null);
  let groupSettling = $state(false);
  let press: { group: Group; pointerId: number; x: number; y: number; el: HTMLElement } | null = null;
  let scroller: HTMLElement | undefined = $state();
  let dragTimer: ReturnType<typeof setInterval> | undefined;
  const DRAG_START = 6;
  const EDGE = 48;

  const draggedIndex = $derived(drag ? romaji.groups.findIndex((g) => g.key === drag!.group.key) : -1);
  /** 見出しのない先頭のグループより前には置けない */
  const firstSlot = $derived(romaji.groups[0]?.title === null ? 1 : 0);
  const groupTargets = $derived.by(() => {
    if (!drag || !drag.layout || draggedIndex < 0) return null;
    return drag.to === draggedIndex
      ? null
      : finalPositions(romaji.groups.length, draggedIndex, drag.to);
  });

  function groupTransform(index: number): string | undefined {
    if (!drag) return undefined;
    if (index === draggedIndex && drag.layout) return `translateY(${drag.dy}px) scale(1.01)`;
    if (!groupTargets || !drag.layout) return undefined;
    const to = drag.layout.blocks[groupTargets[index]];
    const from = drag.layout.blocks[index];
    if (!to || !from) return undefined;
    const d = to.top - from.top;
    return d === 0 ? undefined : `translateY(${d}px)`;
  }

  function onHeadingDown(e: PointerEvent, group: Group) {
    if (e.button !== 0 || filtering || !group.title || drag || rowDrag) return;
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
    drag = { group: p.group, grab, layout: null, y: e.clientY, dy: 0, to: at, closedBefore };
    const end = closedBefore.has(END_GROUP) ? [END_GROUP] : [];
    romaji.closed = new Set([...romaji.groups.map((g) => g.key), ...end]);
    await tick();
    if (!drag || !scroller) return;
    const box = scroller.getBoundingClientRect();
    const scroll = scroller.scrollTop;
    const blocks = [...scroller.querySelectorAll<HTMLElement>(':scope > .tree-block:not(.tree-block-end)')].map((el) => {
      const r = el.getBoundingClientRect();
      return { top: r.top - box.top + scroll, bottom: r.bottom - box.top + scroll };
    });
    drag.layout = { top: p.el.getBoundingClientRect().top, scroll, blocks };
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
    const pointerY = drag.y - box.top + scroller.scrollTop;
    const above = drag.layout.blocks.filter(
      (b, i) => i !== draggedIndex && (b.top + b.bottom) / 2 < pointerY,
    ).length;
    drag.to = Math.max(firstSlot, above);
  }

  async function finishDrag(apply: boolean) {
    clearInterval(dragTimer);
    dragTimer = undefined;
    press = null;
    const d = drag;
    if (!d) return;
    const oldTop = scroller
      ?.querySelector<HTMLElement>(`[data-group-key="${d.group.key}"]`)
      ?.getBoundingClientRect().top;
    groupSettling = true;
    drag = null;
    romaji.closed = d.closedBefore;
    if (apply) romaji.moveGroup(d.group, d.to);
    await tick();
    if (apply && oldTop !== undefined && !reducedMotion()) {
      const el = scroller?.querySelector<HTMLElement>(`[data-group-key="${d.group.key}"]`);
      if (el) {
        const dy = oldTop - el.getBoundingClientRect().top;
        if (Math.abs(dy) >= 1) {
          el.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], {
            duration: 200,
            easing: 'ease-out',
          });
        }
      }
    }
    groupSettling = false;
  }

  // ---- 行の並べ替え ----
  type OpenGroupLayout = {
    group: Group;
    top: number;
    bottom: number;
    cards: { key: number; top: number; bottom: number }[];
  };
  type RowDrag = {
    line: Line;
    fromGroup: Group;
    fromIndex: number;
    step: number;
    grab: number;
    layoutTop: number;
    scroll: number;
    y: number;
    dy: number;
    targetGroup: Group;
    toIndex: number;
    groups: OpenGroupLayout[];
  };
  let rowDrag = $state<RowDrag | null>(null);
  let rowSettling = $state(false);
  let rowPress: { line: Line; group: Group; index: number; pointerId: number; x: number; y: number; el: HTMLElement } | null = null;
  let rowTimer: ReturnType<typeof setInterval> | undefined;

  onDestroy(() => {
    clearInterval(dragTimer);
    clearInterval(rowTimer);
  });

  function onCardDown(e: PointerEvent, line: Line, group: Group, index: number) {
    if (e.button !== 0 || filtering || drag || rowDrag) return;
    if ((e.target as Element).closest('input, textarea, select, button')) return;
    rowPress = { line, group, index, pointerId: e.pointerId, x: e.clientX, y: e.clientY, el: e.currentTarget as HTMLElement };
  }

  function onCardMove(e: PointerEvent) {
    if (rowDrag) {
      rowDrag.y = e.clientY;
      refreshRowDrag();
      return;
    }
    if (!rowPress || e.pointerId !== rowPress.pointerId) return;
    const dx = e.clientX - rowPress.x;
    const dy = e.clientY - rowPress.y;
    if (Math.hypot(dx, dy) < DRAG_START) return;
    if (Math.abs(dy) < Math.abs(dx)) {
      rowPress = null;
      return;
    }
    startRowDrag(e);
  }

  function startRowDrag(e: PointerEvent) {
    const p = rowPress;
    rowPress = null;
    if (!p || !scroller) return;
    const cardRect = p.el.getBoundingClientRect();
    const grab = p.y - cardRect.top;
    try {
      p.el.setPointerCapture(p.pointerId);
    } catch {
      // 捕まえられないときは外で離すと止まらないことがある
    }
    window.getSelection()?.removeAllRanges();
    const box = scroller.getBoundingClientRect();
    const scroll = scroller.scrollTop;
    const groups: OpenGroupLayout[] = [];
    for (const el of scroller.querySelectorAll<HTMLElement>(':scope > .tree-block[data-group-open="true"]')) {
      const groupKey = Number(el.dataset.groupKey);
      // 末尾の規則と他のまとまりのあいだでは、行を動かさない
      if ((groupKey === END_GROUP) !== (p.group.key === END_GROUP)) continue;
      const group = groupKey === END_GROUP ? romaji.end : romaji.groups.find((g) => g.key === groupKey);
      if (!group) continue;
      const r = el.getBoundingClientRect();
      const cards = [...el.querySelectorAll<HTMLElement>('.line-card[data-line-key]')].map((c) => {
        const cr = c.getBoundingClientRect();
        return {
          key: Number(c.dataset.lineKey),
          top: cr.top - box.top + scroll,
          bottom: cr.bottom - box.top + scroll,
        };
      });
      groups.push({ group, top: r.top - box.top + scroll, bottom: r.bottom - box.top + scroll, cards });
    }
    const sourceCards = groups.find((g) => g.group.key === p.group.key)?.cards ?? [];
    let gap = 8;
    if (sourceCards.length >= 2) {
      gap = Math.max(0, sourceCards[1].top - sourceCards[0].bottom);
    }
    const stepPx = cardRect.height + gap;
    rowDrag = {
      line: p.line,
      fromGroup: p.group,
      fromIndex: p.index,
      step: stepPx,
      grab,
      layoutTop: cardRect.top,
      scroll,
      y: e.clientY,
      dy: 0,
      targetGroup: p.group,
      toIndex: p.index,
      groups,
    };
    refreshRowDrag();
    rowTimer = setInterval(refreshRowDrag, 16);
  }

  function refreshRowDrag() {
    if (!rowDrag || !scroller || rowDrag.groups.length === 0) return;
    const box = scroller.getBoundingClientRect();
    if (rowDrag.y < box.top + EDGE) scroller.scrollTop -= 14;
    else if (rowDrag.y > box.bottom - EDGE) scroller.scrollTop += 14;
    const currentTop = rowDrag.layoutTop - (scroller.scrollTop - rowDrag.scroll);
    rowDrag.dy = rowDrag.y - rowDrag.grab - currentTop;

    const pointerY = rowDrag.y - box.top + scroller.scrollTop;
    let target = rowDrag.groups.find((g) => pointerY >= g.top && pointerY <= g.bottom);
    if (!target) {
      if (pointerY < rowDrag.groups[0].top) target = rowDrag.groups[0];
      else {
        target = rowDrag.groups.reduce((best, g) => {
          const dist = Math.min(Math.abs(pointerY - g.top), Math.abs(pointerY - g.bottom));
          const bestDist = Math.min(Math.abs(pointerY - best.top), Math.abs(pointerY - best.bottom));
          return dist < bestDist ? g : best;
        });
      }
    }
    rowDrag.targetGroup = target.group;
    rowDrag.toIndex = target.cards.filter(
      (c) => c.key !== rowDrag!.line.key && (c.top + c.bottom) / 2 < pointerY,
    ).length;
  }

  async function finishRowDrag(apply: boolean) {
    clearInterval(rowTimer);
    rowTimer = undefined;
    rowPress = null;
    const d = rowDrag;
    if (!d) return;
    const oldTop = scroller
      ?.querySelector<HTMLElement>(`.line-card[data-line-key="${d.line.key}"]`)
      ?.getBoundingClientRect().top;
    rowSettling = true;
    rowDrag = null;
    if (apply) romaji.moveLine(d.line, d.targetGroup, d.toIndex);
    await tick();
    if (apply && oldTop !== undefined && !reducedMotion()) {
      const el = scroller?.querySelector<HTMLElement>(`.line-card[data-line-key="${d.line.key}"]`);
      if (el) {
        const dy = oldTop - el.getBoundingClientRect().top;
        if (Math.abs(dy) >= 1) {
          el.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], {
            duration: 180,
            easing: 'ease-out',
          });
        }
      }
    }
    rowSettling = false;
  }

  function lineTransform(groupKey: number, line: Line, index: number): string | undefined {
    if (!rowDrag) return undefined;
    if (rowDrag.line.key === line.key) return `translateY(${rowDrag.dy}px) scale(1.01)`;
    if (groupKey === rowDrag.fromGroup.key) {
      if (rowDrag.targetGroup.key === rowDrag.fromGroup.key) {
        const from = rowDrag.fromIndex;
        const to = rowDrag.toIndex;
        if (from < to && index > from && index <= to) return `translateY(${-rowDrag.step}px)`;
        if (to < from && index >= to && index < from) return `translateY(${rowDrag.step}px)`;
      } else if (index > rowDrag.fromIndex) {
        return `translateY(${-rowDrag.step}px)`;
      }
    }
    return undefined;
  }

  function lineDropMark(group: Group, index: number): 'before' | 'after' | null {
    if (!rowDrag || rowDrag.targetGroup.key !== group.key) return null;
    if (rowDrag.fromGroup.key === group.key) return null;
    const len = group.items.length;
    if (rowDrag.toIndex < len && index === rowDrag.toIndex) return 'before';
    if (rowDrag.toIndex >= len && index === len - 1) return 'after';
    return null;
  }

  /** 「次の入力」を開いている行（行の印）。行全体で入力欄を見せる。空のままフォーカスが行を出たら閉じる */
  let openPending = $state.raw<Set<number>>(new Set());
  /** 次の入力を入力欄で見せる行（値がある、または開いた） */
  const pendingShown = (l: Line) => openPending.has(l.key) || l.pendings.some((p) => p !== '');
  /** 「確定文字」と「読み」を開いている行。扱いは「次の入力」と同じ */
  let openConfirmed = $state.raw<Set<number>>(new Set());
  const hasConfirmed = (l: Line) => l.confirmed.some((c) => c !== '') || l.readings.some((r) => r !== '');
  const confirmedShown = (l: Line) => openConfirmed.has(l.key) || hasConfirmed(l);
  const isConfirmedField = (field: string | undefined) => field === 'confirmed' || field === 'readings';

  // 画面に出ている場所（上から下、左から右）。メモ・グループの名前・行内や末尾の追加ボタンも含む。矢印キー・Tab・Enter はこの並びで動く
  const rows = $derived<CellRef[][]>([
    ...(romaji.hasMemo ? [[MEMO]] : []),
    ...romaji.groups.flatMap((group) => {
      const lines = romaji.visible(group);
      if (filtering && lines.length === 0) return [];
      return [
        ...(group.title ? [[titleRef(group.key)]] : []),
        ...(isClosed(group.key)
          ? []
          : [
              ...lines.flatMap((l) => rowsOf(l, pendingShown(l), true, confirmedShown(l))),
              ...(filtering ? [] : [[addRuleRef(group.key)]]),
            ]),
      ];
    }),
    ...(filtering ? [] : [[ADD_GROUP]]),
    ...(!endShown || isClosed(END_GROUP)
      ? []
      : [
          // 末尾の規則はキーと出力だけ
          ...endLines.flatMap((l) => {
            const [keys, outputs] = rowsOf(l, false);
            return [[...keys, addItemRef(l.key)], outputs];
          }),
          ...(filtering ? [] : [[addRuleRef(END_GROUP)]]),
        ]),
  ]);
  const lineOf = (key: number) => romaji.lines.find((l) => l.key === key);

  /** 選んでいるセルの印（`cellId`） */
  let active = $state<string | null>(null);
  /** キーを入力しているところ。`fresh`: 足したばかりの行・項目（何も入れずにやめると取り消す） */
  let capture = $state<{ line: Line; index: number; fresh: 'line' | 'item' | null; groupKey?: number } | null>(null);

  onMount(() => {
    void romaji.open();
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
    field: element.dataset.field as CellField,
    index: Number(element.dataset.index),
  });
  const cellElement = (id: string) => document.querySelector<HTMLElement>(`[data-cell="${id}"]`);
  /** 直前に選んでいた規則のセル・ボタン（メモ・グループ名は含めない）。Tab でセルの並びに入るときの最初のフォーカス先にする */
  let anchor = $state<string | null>(null);
  const isRuleCell = (c: CellRef): c is CellRef & { field: Field } =>
    c.field === 'keys' || isConfirmedField(c.field) || c.field === 'outputs' || c.field === 'pendings';
  const isTabCell = (c: CellRef): boolean => c.field !== 'memo' && c.field !== 'title';
  /** Tab で入れるセル（直前に選んでいたセル。なければ、最初の規則セルまたは先頭） */
  const current = $derived.by(() => {
    const cells = rows.flat().filter(isTabCell);
    if (cells.find((c) => cellId(c) === anchor)) return anchor;
    const first = cells.find(isRuleCell) ?? cells[0];
    return first ? cellId(first) : null;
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
    if (isTabCell(at)) anchor = id;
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

  /** 保存。変更がないとき・保存できないときは何もしない。読み込んだあとファイルが外で変わっていれば、上書きしてよいか確認する */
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
    if ((await romaji.save()) && romaji.unusedCount > 0) ui.toast(`使われない規則が ${romaji.unusedCount} 件あります`);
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

  // 元に戻す・やり直すと、開いていた「確定文字」「次の入力」は、値のあるものだけに戻る
  function undoEdit() {
    romaji.undo();
    openPending = new Set();
    openConfirmed = new Set();
  }
  function redoEdit() {
    romaji.redo();
    openPending = new Set();
    openConfirmed = new Set();
  }

  // ---- 入力欄のセル（確定文字・読み・出力・次の入力）----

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
    // 確定文字と読みも、どちらも空のまま外へ出たら閉じる
    if (isConfirmedField(at.field) && openConfirmed.has(at.line)) {
      const to = e.relatedTarget instanceof HTMLElement ? e.relatedTarget : null;
      if (isConfirmedField(to?.dataset.field) && Number(to?.dataset.line) === at.line) return;
      const l = lineOf(at.line);
      if (l && !hasConfirmed(l)) {
        const next = new Set(openConfirmed);
        next.delete(at.line);
        openConfirmed = next;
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
    if (at.field === 'memo' || at.field === 'title') {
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

    if (element instanceof HTMLInputElement && isRuleCell(at)) {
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

    if (element instanceof HTMLButtonElement) {
      if (direction) {
        e.preventDefault();
        void select(move(rows, at, direction));
      } else if (e.key === 'Tab') {
        const to = step(rows, at, e.shiftKey ? -1 : 1);
        if (cellId(to) !== cellId(at)) {
          e.preventDefault();
          void select(to);
        }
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

  /** 行全体に「確定文字」と「読み」の入力欄を出して、最初の欄へ移る */
  async function openConfirmedCells(l: Line) {
    openConfirmed = new Set(openConfirmed).add(l.key);
    await select({ line: l.key, field: 'confirmed', index: 0 });
  }

  /** キーのセルで Delete: その項目（対の出力・次の入力なども）を消す。キーがなくなれば、行ごと消える */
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
    capture = { line, index: 0, fresh: 'line', groupKey: group.key };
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
    const { line, index, fresh, groupKey } = capture;
    capture = null;
    // 足したばかりの行・項目は、何も入れずにやめると、足す前に戻す
    if (fresh) {
      romaji.rollback();
      if (fresh === 'line' && groupKey !== undefined) void select(addRuleRef(groupKey));
      else if (fresh === 'item') void select(addItemRef(line.key));
    } else void select({ line: line.key, field: 'keys', index });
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
    title="Enter でキーを入力、Delete でこの項目を削除"
    onclick={() => void select({ line: l.key, field: 'keys', index })}
    ondblclick={() => void begin({ line: l.key, field: 'keys', index })}
  >
    {#if text === ''}
      <span class="cell-hint">キー…</span>
    {:else if keys}
      {@const mixed = keys.seps.some((s) => s !== '')}
      {#each keys.tokens as token, i}
        {#if i > 0 && keys.seps[i - 1] !== ''}<span class="key-sep">{keys.seps[i - 1]}</span>
        {:else if i > 0 && mixed}<span class="key-next">→</span>{/if}
        <kbd class="kbd key-chip">{showToken(token, romaji.names)}</kbd>
      {/each}
    {:else}
      <kbd class="kbd key-chip key-unknown" title="読めないキー列">{text}</kbd>
    {/if}
  </div>
{/snippet}

{#snippet textCell(l: Line, field: Exclude<Field, 'keys'>, index: number)}
  {@const id = cellId({ line: l.key, field, index })}
  <input
    class="input cell-input"
    class:cell-active={active === id}
    class:cell-small={field === 'pendings' || field === 'readings'}
    tabindex={tabbable(id)}
    data-cell={id}
    data-line={l.key}
    data-field={field}
    data-index={index}
    value={valueOf(l, field, index)}
    placeholder={CELL_NAMES[field]}
    aria-label={CELL_NAMES[field]}
    title={field === 'confirmed' || field === 'readings' ? CELL_NAMES[field] : undefined}
    autocomplete="off"
    spellcheck="false"
    onfocus={onInputFocus}
    onblur={onInputBlur}
    onmousedown={onInputMouseDown}
  />
{/snippet}

{#snippet lineView(l: Line, group: Group, lineIndex: number)}
  {@const atEnd = group.key === END_GROUP}
  {@const withPendings = !atEnd && pendingShown(l)}
  {@const withConfirmed = !atEnd && confirmedShown(l)}
  {@const dropLine = lineDropMark(group, lineIndex)}
  {@const addItemId = cellId(addItemRef(l.key))}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="line-card"
    class:line-card-dragging={rowDrag?.line.key === l.key}
    class:drop-before={dropLine === 'before'}
    class:drop-after={dropLine === 'after'}
    data-line-key={l.key}
    style:transform={lineTransform(group.key, l, lineIndex)}
    onpointerdown={(e) => onCardDown(e, l, group, lineIndex)}
    onpointermove={onCardMove}
    onpointerup={() => void finishRowDrag(true)}
    onpointercancel={() => void finishRowDrag(false)}
  >
    <div class="card-items">
      {#each l.keys as _, i}
        <div class="card-item">
          {@render keyCell(l, i)}
          {#if withConfirmed}
            {@render textCell(l, 'confirmed', i)}
            {@render textCell(l, 'readings', i)}
          {/if}
          {@render textCell(l, 'outputs', i)}
          {#if withPendings}{@render textCell(l, 'pendings', i)}{/if}
        </div>
      {/each}
      <div class="card-side">
        <div class="card-side-row">
          <IconButton
            label="項目を足す"
            icon={Plus}
            iconSize={15}
            active={active === addItemId}
            tabindex={tabbable(addItemId)}
            data-cell={addItemId}
            data-line={l.key}
            data-field="addItem"
            data-index="0"
            onclick={() => addItem(l)}
          />
          {#if !atEnd && !withConfirmed}
            {@const addConfirmedId = cellId(addConfirmedRef(l.key))}
            <IconButton
              label="確定文字を足す"
              icon={Pin}
              iconSize={15}
              active={active === addConfirmedId}
              tabindex={tabbable(addConfirmedId)}
              data-cell={addConfirmedId}
              data-line={l.key}
              data-field="addConfirmed"
              data-index="0"
              onclick={() => void openConfirmedCells(l)}
            />
          {/if}
        </div>
        {#if !atEnd && !withPendings}
          {@const addPendingId = cellId(addPendingRef(l.key))}
          <IconButton
            label="次の入力を足す"
            icon={CornerDownRight}
            iconSize={15}
            active={active === addPendingId}
            tabindex={tabbable(addPendingId)}
            data-cell={addPendingId}
            data-line={l.key}
            data-field="addPending"
            data-index="0"
            onclick={() => void openPendings(l)}
          />
        {/if}
      </div>
    </div>
    {#each romaji.unused.get(l.key) ?? [] as found (found.by)}
      <StatusLine kind="warn" icon={TriangleAlert}>{unusedWarning(found)}</StatusLine>
    {/each}
  </div>
{/snippet}

{#snippet groupView(group: Group, index: number)}
  {@const visibleLines = romaji.visible(group)}
  {#if !filtering || visibleLines.length > 0}
    {@const closed = isClosed(group.key)}
    <div
      class="tree-block"
      class:tree-block-dragging={drag?.group.key === group.key}
      data-group-key={group.key}
      data-group-open={!closed}
      style:transform={groupTransform(index)}
    >
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="tree-heading"
        data-title={group.title?.key}
        onpointerdown={(e) => onHeadingDown(e, group)}
        onpointermove={onHeadingMove}
        onpointerup={() => void finishDrag(true)}
        onpointercancel={() => void finishDrag(false)}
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
          <IconButton label="このグループを削除" icon={Trash2} iconSize={15} onclick={() => removeGroup(group)} />
        </span>
      </div>
      {#if !closed}
        <div class="tree-body" transition:visibleSlide={{ enabled: canSlide() }}>
          {#each group.notes as note (note.key)}
            <div class="tree-comment selectable">{titleOf(note)}</div>
          {/each}
          {#each visibleLines as l, lineIndex (l.key)}
            {@render lineView(l, group, lineIndex)}
          {/each}
          {#if !filtering}{@render addRow(group)}{/if}
        </div>
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet addRow(group: Group)}
  {@const addRuleId = cellId(addRuleRef(group.key))}
  <button
    type="button"
    class="tree-add-row"
    class:cell-active={active === addRuleId}
    class:drop-empty={rowDrag && rowDrag.targetGroup.key === group.key && group.items.length === 0}
    tabindex={tabbable(addRuleId)}
    data-cell={addRuleId}
    data-line={group.key}
    data-field="addRule"
    data-index="0"
    onclick={() => addRule(group)}
  >
    <Plus size={15} />
    <span>行を追加</span>
  </button>
{/snippet}

{#snippet endView()}
  {@const closed = isClosed(END_GROUP)}
  <div class="tree-block tree-block-end" data-group-key={END_GROUP} data-group-open={!closed}>
    <div class="tree-heading tree-heading-end">
      <button class="tree-toggle" onclick={() => romaji.toggle(END_GROUP)} aria-expanded={!closed} aria-label={closed ? '開く' : '閉じる'}>
        {#if closed}<ChevronRight size={15} />{:else}<ChevronDown size={15} />{/if}
      </button>
      <span class="tree-title tree-title-fixed">末尾の規則</span>
      <span class="tree-count">{romaji.end.items.reduce((n, l) => n + l.keys.length, 0)} 規則</span>
    </div>
    {#if !closed}
      <div class="tree-body" transition:visibleSlide={{ enabled: canSlide() }}>
        {#each romaji.end.notes as note (note.key)}
          <div class="tree-comment selectable">{titleOf(note)}</div>
        {/each}
        {#each endLines as l, lineIndex (l.key)}
          {@render lineView(l, romaji.end, lineIndex)}
        {/each}
        {#if !filtering}{@render addRow(romaji.end)}{/if}
      </div>
    {/if}
  </div>
{/snippet}

<svelte:window
  onkeydowncapture={(e) => {
    if ((drag || rowDrag) && e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      if (drag) void finishDrag(false);
      if (rowDrag) void finishRowDrag(false);
    }
  }}
/>

<div class="page">
  <PanelBar>
    <h1 class="page-title">ローマ字表{#if romaji.loaded && !romaji.disabled}<span class="count">{romaji.ruleCount} 規則</span>{/if}</h1>
    {#snippet actions()}
      <IconButton label="元に戻す（Ctrl+Z）" icon={Undo2} disabled={!romaji.canUndo} onclick={undoEdit} />
      <IconButton label="やり直す（Ctrl+Shift+Z）" icon={Redo2} disabled={!romaji.canRedo} onclick={redoEdit} />
      <Button icon={FilePen} onclick={openFile}>tsv を開く</Button>
      <Button icon={RotateCcw} disabled={!romaji.dirty || romaji.saving} onclick={() => romaji.discard()}>変更を破棄</Button>
      <Button variant="primary" icon={Save} disabled={!romaji.dirty || romaji.problem !== null || romaji.saving} onclick={saveNow}
        >{romaji.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  {#if romaji.disabled}
    <div class="page-notes">
      <p class="page-empty">settings.jsonc に "romaji": "romaji.tsv" の指定がありません（docs/romaji.md）。</p>
    </div>
  {:else}
    <!-- スクロールしない上の部分だけに色を付ける（規則のカードはページの地の上に置く） -->
    <div class="page-head">
      <div class="page-tools">
        <TextInput class="filter" bind:value={romaji.filter} placeholder="絞り込み" aria-label="絞り込み" />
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
              <Button onclick={() => romaji.discard()}>変更を破棄して再読み込み</Button>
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
          class:tree-settling={groupSettling}
          class:row-settling={rowSettling}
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
            <p class="page-empty">規則はまだありません。</p>
          {/if}
          {#if !filtering}
            {@const addGroupId = cellId(ADD_GROUP)}
            <button
              type="button"
              class="tree-add-group"
              class:cell-active={active === addGroupId}
              tabindex={tabbable(addGroupId)}
              data-cell={addGroupId}
              data-line="0"
              data-field="addGroup"
              data-index="0"
              onclick={addGroup}
            >
              <FolderPlus size={16} />
              <span>グループを追加</span>
            </button>
          {/if}
          {#if romaji.loaded && endShown}{@render endView()}{/if}
        </div>
      </div>
    </div>
  {/if}
</div>

{#if capture}
  {#key capture.line.key + ':' + capture.index}
    <KeyCapture names={romaji.names} onsave={saveKey} oncancel={cancelKey} />
  {/key}
{/if}

<style>
  .tools-label {
    color: var(--text-muted);
    font-size: var(--fs-sm);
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
  /* 末尾の規則は動かせない */
  .tree-heading-end {
    cursor: default;
  }
  .tree-block {
    transition: transform 180ms ease;
  }
  .tree-block-dragging,
  .tree-settling .tree-block {
    transition: none;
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
  .tree-body {
    overflow: hidden;
  }
  .tree-add-row,
  .tree-add-group {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    width: calc(100% - var(--space-5) * 2);
    margin: var(--space-2) var(--space-5);
    padding: var(--space-2) var(--space-4);
    border: 1px dashed var(--border);
    border-radius: var(--radius);
    background: none;
    color: var(--text-muted);
    font: inherit;
    font-size: var(--fs-sm);
    cursor: pointer;
    transition: border-color 120ms ease, color 120ms ease, background-color 120ms ease;
  }
  .tree-add-group {
    margin-top: var(--space-4);
    padding: var(--space-3) var(--space-4);
    font-size: var(--fs-base);
  }
  .tree-add-row:hover,
  .tree-add-row:focus,
  .tree-add-row:focus-visible,
  .tree-add-row.cell-active,
  .tree-add-group:hover,
  .tree-add-group:focus,
  .tree-add-group:focus-visible,
  .tree-add-group.cell-active,
  .drop-empty {
    border-color: var(--accent);
    color: var(--accent);
    background: var(--surface-2);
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
    cursor: grab;
    touch-action: pan-x;
    transition: transform 180ms ease;
  }
  .line-card-dragging,
  .row-settling .line-card {
    transition: none;
  }
  .line-card-dragging {
    position: relative;
    z-index: 2;
    background: var(--surface);
    box-shadow: var(--shadow);
    opacity: 0.95;
    cursor: grabbing;
  }
  @media (prefers-reduced-motion: reduce) {
    .tree-block,
    .line-card {
      transition: none;
    }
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
  .card-side-row {
    display: flex;
    gap: var(--space-2);
  }
  .card-item {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 92px;
  }

  /* セル: 選んでいるセルは枠で示す。キー以外は、移るとそのまま入力できる */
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
  .key-next {
    color: var(--text-muted);
  }
  .key-sep {
    color: var(--accent);
    font-weight: var(--fw-bold);
  }
  .key-unknown {
    color: var(--danger, #e5484d);
  }
</style>
