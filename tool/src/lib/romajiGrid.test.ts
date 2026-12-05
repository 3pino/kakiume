import { describe, expect, it } from 'vitest';
import {
  addItem,
  cellId,
  cellText,
  move,
  outputMode,
  pendingMode,
  removeItem,
  rowsOf,
  setValue,
  step,
  toggleShared,
  valueOf,
  type GridLine,
} from './romajiGrid';

const line = (key: number, keys: string[], outputs: string[], pendings: string[] = [], options: string[] = []): GridLine => ({
  key,
  keys,
  outputs,
  pendings,
  options,
});
const ids = (rows: ReturnType<typeof rowsOf>) => rows.map((row) => row.map(cellId));

describe('セルの並び', () => {
  it('キーが 1 つの行は 1 行、2 つ以上は 項目・出力・残す入力・オプションの行', () => {
    expect(ids(rowsOf(line(1, ['KA'], ['か'])))).toEqual([['1:keys:0', '1:outputs:0', '1:pendings:0', '1:options:0']]);
    expect(ids(rowsOf(line(2, ['SA', 'SI'], ['さ', 'し'])))).toEqual([
      ['2:keys:0', '2:keys:1'],
      ['2:outputs:0', '2:outputs:1'],
      ['2:pendings:0'], // 残す入力がないときは、空のセル 1 つ
      ['2:options:0'],
    ]);
    // 出力が 1 つなら全部に同じで、セルも 1 つ
    const shared = line(3, ['BB', 'CC'], ['っ'], ['B', 'C']);
    expect(outputMode(shared)).toBe('shared');
    expect(pendingMode(shared)).toBe('each');
    expect(ids(rowsOf(shared)).map((row) => row.length)).toEqual([2, 1, 2, 1]);
    expect(outputMode(line(4, ['A'], ['あ']))).toBe('each');
  });

  it('矢印は同じ行・列の隣へ。端では動かず、上下は列の番号が近いセルへ', () => {
    const rows = [...rowsOf(line(1, ['KA'], ['か'])), ...rowsOf(line(2, ['SA', 'SI', 'SU'], ['さ', 'し', 'す']))];
    const at = rows[0][1]; // 1 行目の出力
    expect(cellId(move(rows, at, 'left'))).toBe('1:keys:0');
    expect(cellId(move(rows, rows[0][0], 'left'))).toBe('1:keys:0');
    expect(cellId(move(rows, at, 'down'))).toBe('2:keys:1');
    expect(cellId(move(rows, rows[1][2], 'right'))).toBe('2:keys:2');
    expect(cellId(move(rows, rows[1][2], 'down'))).toBe('2:outputs:2');
    // 1 つしかない行へ下りるときは、その 1 つ
    expect(cellId(move(rows, rows[2][2], 'down'))).toBe('2:pendings:0');
    expect(cellId(move(rows, rows[1][1], 'up'))).toBe('1:outputs:0');
    // Tab は読む順
    expect(cellId(step(rows, rows[0][3], 1))).toBe('2:keys:0');
    expect(cellId(step(rows, rows[0][0], -1))).toBe('1:keys:0');
  });
});

describe('セルの値', () => {
  it('1 つのセルの文字は 1 つの項目になる（カンマと空白は書き方を変える）', () => {
    expect(cellText('a,b c')).toBe('a\\,b\\sc');
    expect(cellText('a\\,b')).toBe('a\\,b'); // 書いてあるエスケープはそのまま
    const l = line(1, ['KA', 'KI'], ['か', 'き']);
    setValue(l, 'outputs', 1, ' き,ん ');
    expect(l.outputs).toEqual(['か', 'き\\,ん']);
    expect(valueOf(l, 'outputs', 1)).toBe('き\\,ん');
  });

  it('オプションは空白で並べた 1 つのセル。残す入力は、空にすると「なし」', () => {
    const l = line(1, ['KA'], ['か']);
    setValue(l, 'options', 0, '@fixed  @reading=かんじ');
    expect(l.options).toEqual(['@fixed', '@reading=かんじ']);
    expect(valueOf(l, 'options', 0)).toBe('@fixed @reading=かんじ');
    setValue(l, 'pendings', 0, 'k');
    expect(l.pendings).toEqual(['k']);
    setValue(l, 'pendings', 0, '');
    expect(l.pendings).toEqual([]);
    // キーごとの残す入力は、空にしても項目は残る（足りないと検査で分かる）
    const each = line(2, ['A', 'B'], ['x', 'y'], ['a', 'b']);
    setValue(each, 'pendings', 1, '');
    expect(each.pendings).toEqual(['a', '']);
  });
});

describe('項目', () => {
  it('足すと、キーごとの出力・残す入力も 1 つ足す。共通のものは足さない', () => {
    const l = line(1, ['KA'], ['か'], ['k']);
    addItem(l);
    expect([l.keys, l.outputs, l.pendings]).toEqual([['KA', ''], ['か', ''], ['k', '']]);
    toggleShared(l, 'pendings');
    expect(l.pendings).toEqual(['k']);
    addItem(l);
    expect([l.keys.length, l.outputs.length, l.pendings.length]).toEqual([3, 3, 1]);
  });

  it('消すと、対の出力・残す入力も消える。共通のものは残る', () => {
    const l = line(1, ['A', 'B', 'C'], ['x', 'y', 'z'], ['p']);
    removeItem(l, 1);
    expect([l.keys, l.outputs, l.pendings]).toEqual([['A', 'C'], ['x', 'z'], ['p']]);
    removeItem(l, 0);
    removeItem(l, 0);
    expect(l.keys).toEqual([]);
  });

  it('共通と、キーごとを切り替える', () => {
    const l = line(1, ['A', 'B', 'C'], ['x']);
    toggleShared(l, 'outputs');
    expect(l.outputs).toEqual(['x', 'x', 'x']);
    l.outputs[1] = 'y';
    toggleShared(l, 'outputs');
    expect(l.outputs).toEqual(['x']);
    // 残す入力がないときは何もしない
    toggleShared(l, 'pendings');
    expect(l.pendings).toEqual([]);
  });
});
