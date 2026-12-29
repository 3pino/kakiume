// ローマ字表のセルの操作。1 行 = 1 つの規則行で、項目（キー・確定文字・読み・出力・次の入力の組）を横に並べる
// （`KA,KI,KU  か,き,く`）。出力と次の入力は、キーごとに 1 つ（次の入力が空なら、そのキーは何も残さない）。確定文字と読みもキーごと。

export type Field = 'keys' | 'confirmed' | 'readings' | 'outputs' | 'pendings';

/** 規則行のセルを持つ部分 */
export type GridLine = {
  key: number;
  keys: string[];
  confirmed: string[];
  readings: string[];
  outputs: string[];
  pendings: string[];
};

/** 上下の矢印で行き来する場所: 規則のセルの他、メモ（`memo`）・グループの名前（`title`）・行内/一覧の追加ボタンもある */
export type CellField = Field | 'title' | 'memo' | 'addItem' | 'addConfirmed' | 'addPending' | 'addRule' | 'addGroup';
export type CellRef = { line: number; field: CellField; index: number };

export const cellId = (c: CellRef): string => `${c.line}:${c.field}:${c.index}`;

/** メモの欄 */
export const MEMO: CellRef = { line: 0, field: 'memo', index: 0 };
/** グループの名前の欄 */
export const titleRef = (group: number): CellRef => ({ line: group, field: 'title', index: 0 });
/** 行末の「項目を足す」ボタン */
export const addItemRef = (line: number): CellRef => ({ line, field: 'addItem', index: 0 });
/** 行末の「確定文字を足す」ボタン */
export const addConfirmedRef = (line: number): CellRef => ({ line, field: 'addConfirmed', index: 0 });
/** 行末の「次の入力を足す」ボタン */
export const addPendingRef = (line: number): CellRef => ({ line, field: 'addPending', index: 0 });
/** グループ末尾の「行を追加」ボタン */
export const addRuleRef = (group: number): CellRef => ({ line: group, field: 'addRule', index: 0 });
/** 一覧末尾の「グループを追加」ボタン */
export const ADD_GROUP: CellRef = { line: 0, field: 'addGroup', index: 0 };

/** 1 行が持つセルの並び（画面の上から下の段ごと）: キー、開いていれば確定文字と読み、出力、開いていれば次の入力 */
export function rowsOf(l: GridLine, withPendings = true, withButtons = false, withConfirmed = false): CellRef[][] {
  const each = (field: Field): CellRef[] => l.keys.map((_, index) => ({ line: l.key, field, index }));
  const keys = withButtons ? [...each('keys'), addItemRef(l.key), ...(withConfirmed ? [] : [addConfirmedRef(l.key)])] : each('keys');
  const outputs = withButtons && !withPendings ? [...each('outputs'), addPendingRef(l.key)] : each('outputs');
  return [keys, ...(withConfirmed ? [each('confirmed'), each('readings')] : []), outputs, ...(withPendings ? [each('pendings')] : [])];
}

export type Direction = 'left' | 'right' | 'up' | 'down';

const locate = (rows: readonly (readonly CellRef[])[], at: CellRef): [number, number] => {
  const id = cellId(at);
  for (let r = 0; r < rows.length; r++) {
    const c = rows[r].findIndex((cell) => cellId(cell) === id);
    if (c >= 0) return [r, c];
  }
  return [-1, -1];
};

/** 矢印キーで動いた先（端では動かない）。上下は、同じ項目の次の段へ（行をまたぐときは、近い項目へ） */
export function move(rows: readonly (readonly CellRef[])[], at: CellRef, direction: Direction): CellRef {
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

/** Tab・Enter で動いた先（読む順。端では動かない） */
export function step(rows: readonly (readonly CellRef[])[], at: CellRef, by: 1 | -1): CellRef {
  const all = rows.flat();
  const i = all.findIndex((c) => cellId(c) === cellId(at));
  return all[Math.min(all.length - 1, Math.max(0, i + by))] ?? at;
}

// ---- 値 ----

/** セルの文字（ファイルに書いたまま） */
export const valueOf = (l: GridLine, field: Field, index: number): string => l[field][index] ?? '';

/** 1 つのセルに書いた文字は 1 つの項目。カンマと空白は、項目の区切りにならないよう `\,`・`\s` にする */
export function cellText(text: string): string {
  let out = '';
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '\\' && i + 1 < text.length) {
      out += c + text[++i];
    } else if (c === ',') out += '\\,';
    else if (c === ' ') out += '\\s';
    else if (c === '\t') out += '\\t';
    else out += c;
  }
  return out;
}

/** セルの文字を書き込む */
export function setValue(l: GridLine, field: Field, index: number, text: string): void {
  l[field][index] = cellText(text.trim());
}

// ---- 項目 ----

/** 項目（キーと、対の確定文字・読み・出力・次の入力）を最後に足す */
export function addItem(l: GridLine): void {
  l.keys.push('');
  l.confirmed.push('');
  l.readings.push('');
  l.outputs.push('');
  l.pendings.push('');
}

/** i 番目の項目を取り除く。キーがなくなったら、行を消す印として keys が空になる */
export function removeItem(l: GridLine, index: number): void {
  l.keys.splice(index, 1);
  l.confirmed.splice(index, 1);
  l.readings.splice(index, 1);
  l.outputs.splice(index, 1);
  l.pendings.splice(index, 1);
}
