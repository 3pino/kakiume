// ローマ字表のセルの操作（表計算のように、セルを選んで移動し、Enter でそのセルだけ編集する）。
// 1 行 = 1 つの規則行。キー・出力・残す入力は、カンマで区切った項目が n 番目どうし対になる
// （`KA,KI,KU  か,き,く`）。出力と残す入力は、項目が 1 つなら全部のキーに同じものが使われる。

export type Field = 'keys' | 'outputs' | 'pendings' | 'options';

/** 規則行のセルを持つ部分 */
export type GridLine = {
  key: number;
  keys: string[];
  outputs: string[];
  pendings: string[];
  options: string[];
};

export type CellRef = { line: number; field: Field; index: number };

export const cellId = (c: CellRef): string => `${c.line}:${c.field}:${c.index}`;

/** 残す入力の形: なし・全部に同じ 1 つ・キーごと */
export type Mode = 'none' | 'shared' | 'each';

/** 出力の形（キーが 1 つなら、共通ではなく「キーごと」） */
export function outputMode(l: Pick<GridLine, 'keys' | 'outputs'>): Mode {
  return l.outputs.length === 1 && l.keys.length > 1 ? 'shared' : 'each';
}

export function pendingMode(l: Pick<GridLine, 'keys' | 'pendings'>): Mode {
  if (l.pendings.length === 0) return 'none';
  return l.pendings.length === 1 && l.keys.length > 1 ? 'shared' : 'each';
}

/** 1 行が持つセルの並び（画面の上から下の行ごと）。キーが 1 つの行は 1 行、それ以外は 項目の行・出力・残す入力・オプション */
export function rowsOf(l: GridLine): CellRef[][] {
  const cell = (field: Field, index: number): CellRef => ({ line: l.key, field, index });
  const count = (mode: Mode) => (mode === 'each' ? l.keys.length : 1);
  const each = (field: Field, n: number) => Array.from({ length: n }, (_, i) => cell(field, i));
  if (l.keys.length <= 1) {
    return [[cell('keys', 0), cell('outputs', 0), cell('pendings', 0), cell('options', 0)]];
  }
  return [
    each('keys', l.keys.length),
    each('outputs', count(outputMode(l))),
    each('pendings', count(pendingMode(l))),
    each('options', 1),
  ];
}

export type Direction = 'left' | 'right' | 'up' | 'down';

/** 矢印キーで動いた先（端では動かない） */
export function move(rows: readonly (readonly CellRef[])[], at: CellRef, direction: Direction): CellRef {
  const id = cellId(at);
  const r = rows.findIndex((row) => row.some((c) => cellId(c) === id));
  if (r < 0) return at;
  const c = rows[r].findIndex((cell) => cellId(cell) === id);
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

/** Tab で動いた先（読む順。端では動かない） */
export function step(rows: readonly (readonly CellRef[])[], at: CellRef, by: 1 | -1): CellRef {
  const all = rows.flat();
  const i = all.findIndex((c) => cellId(c) === cellId(at));
  return all[Math.min(all.length - 1, Math.max(0, i + by))] ?? at;
}

// ---- 値 ----

/** セルの文字（ファイルに書いたまま。オプションは空白で並べる） */
export function valueOf(l: GridLine, field: Field, index: number): string {
  if (field === 'options') return l.options.join(' ');
  return l[field][index] ?? '';
}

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

/** セルの文字を書き込む（残す入力は、空にすると「なし」） */
export function setValue(l: GridLine, field: Field, index: number, text: string): void {
  if (field === 'options') {
    l.options = text.split(/\s+/).filter((option) => option !== '');
    return;
  }
  const value = cellText(text.trim());
  if (field === 'pendings' && (l.keys.length <= 1 || pendingMode(l) !== 'each')) {
    l.pendings = value === '' ? [] : [value];
    return;
  }
  l[field][index] = value;
}

// ---- 項目 ----

/** 項目（キーと、対の出力・残す入力）を最後に足す。共通の出力・残す入力はそのまま */
export function addItem(l: GridLine): void {
  const n = l.keys.length;
  l.keys.push('');
  if (l.outputs.length === n) l.outputs.push('');
  if (l.pendings.length === n) l.pendings.push('');
}

/** i 番目の項目を取り除く。キーがなくなったら、行を消す印として keys が空になる */
export function removeItem(l: GridLine, index: number): void {
  const n = l.keys.length;
  l.keys.splice(index, 1);
  if (l.outputs.length === n) l.outputs.splice(index, 1);
  if (l.pendings.length === n) l.pendings.splice(index, 1);
}

/** 出力・残す入力を、キーごとの値にする（共通の値を全部に写す）／全部に同じ 1 つにする（先頭の値） */
export function toggleShared(l: GridLine, field: 'outputs' | 'pendings'): void {
  const n = l.keys.length;
  if (n < 2 || l[field].length === 0) return;
  if (l[field].length === 1) l[field] = Array.from({ length: n }, () => l[field][0]);
  else l[field] = [l[field][0]];
}
