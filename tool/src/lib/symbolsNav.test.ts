import { describe, expect, it } from 'vitest';
import {
  SYMBOLS_MEMO,
  atInputEdge,
  moveSymbol,
  stepSymbol,
  symbolCellId,
  type SymbolCellRef,
} from './symbolsNav';

const row = (key: number, count: number): SymbolCellRef[] =>
  Array.from({ length: count }, (_, idx) => ({ kind: 'item', row: key, idx }));

describe('記号入力の矢印キー移動', () => {
  it('上下キーで行とメモを行き来し、左右キーで同じ行の項目を移る', () => {
    const grid: SymbolCellRef[][] = [[SYMBOLS_MEMO], row(1, 3), row(2, 2)];
    expect(symbolCellId(moveSymbol(grid, SYMBOLS_MEMO, 'down'))).toBe('1:0');
    expect(symbolCellId(moveSymbol(grid, row(1, 3)[2], 'up'))).toBe('memo');
    expect(symbolCellId(moveSymbol(grid, row(1, 3)[0], 'right'))).toBe('1:1');
    expect(symbolCellId(moveSymbol(grid, row(1, 3)[0], 'left'))).toBe('1:0');
    expect(symbolCellId(moveSymbol(grid, row(1, 3)[2], 'down'))).toBe('2:1');
    expect(symbolCellId(moveSymbol(grid, row(2, 2)[1], 'right'))).toBe('2:1');
    expect(symbolCellId(stepSymbol(grid, row(1, 3)[2], 1))).toBe('2:0');
    expect(symbolCellId(stepSymbol(grid, row(2, 2)[0], -1))).toBe('1:2');
  });

  it('全体選択中・空欄・端にあるときだけ左右移動の境界とみなす', () => {
    expect(atInputEdge(0, 3, 3, 'left')).toBe(true);
    expect(atInputEdge(0, 3, 3, 'right')).toBe(true);
    expect(atInputEdge(0, 0, 3, 'left')).toBe(true);
    expect(atInputEdge(0, 0, 3, 'right')).toBe(false);
    expect(atInputEdge(3, 3, 3, 'right')).toBe(true);
    expect(atInputEdge(3, 3, 3, 'left')).toBe(false);
    expect(atInputEdge(1, 1, 3, 'left')).toBe(false);
    expect(atInputEdge(1, 1, 3, 'right')).toBe(false);
  });
});
