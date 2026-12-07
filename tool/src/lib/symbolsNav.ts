export type SymbolCellRef = { kind: 'memo' } | { kind: 'item'; row: number; idx: number };
export type SymbolDirection = 'left' | 'right' | 'up' | 'down';

export const SYMBOLS_MEMO: SymbolCellRef = { kind: 'memo' };

export function symbolCellId(c: SymbolCellRef): string {
  return c.kind === 'memo' ? 'memo' : `${c.row}:${c.idx}`;
}

const locate = (rows: readonly (readonly SymbolCellRef[])[], at: SymbolCellRef): [number, number] => {
  const id = symbolCellId(at);
  for (let r = 0; r < rows.length; r++) {
    const c = rows[r].findIndex((cell) => symbolCellId(cell) === id);
    if (c >= 0) return [r, c];
  }
  return [-1, -1];
};

/** 矢印キーでフォーカスを移す先（左右は同じ行内、上下は隣の行の近い列） */
export function moveSymbol(
  rows: readonly (readonly SymbolCellRef[])[],
  at: SymbolCellRef,
  direction: SymbolDirection,
): SymbolCellRef {
  const [r, c] = locate(rows, at);
  if (r < 0) return at;
  switch (direction) {
    case 'left':
      return rows[r][Math.max(0, c - 1)];
    case 'right':
      return rows[r][Math.min(rows[r].length - 1, c + 1)];
    case 'up':
    case 'down': {
      const to = r + (direction === 'up' ? -1 : 1);
      if (to < 0 || to >= rows.length) return at;
      return rows[to][Math.min(c, rows[to].length - 1)];
    }
  }
}

/** Enter / Shift+Enter で読む順に前後へ移す先 */
export function stepSymbol(
  rows: readonly (readonly SymbolCellRef[])[],
  at: SymbolCellRef,
  by: 1 | -1,
): SymbolCellRef {
  const all = rows.flat();
  const i = all.findIndex((c) => symbolCellId(c) === symbolCellId(at));
  return all[Math.min(all.length - 1, Math.max(0, i + by))] ?? at;
}

/** 入力欄で左右の矢印キーが隣の欄へ移ってよいか（全体選択中、またはキャレットが端にある） */
export function atInputEdge(
  from: number | null,
  to: number | null,
  length: number,
  direction: 'left' | 'right',
): boolean {
  if (from === null || to === null) return true;
  if (from === 0 && to === length) return true;
  return direction === 'left' ? from === 0 && to === 0 : from === length && to === length;
}
