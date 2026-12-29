import { describe, expect, it } from 'vitest';
import {
  ADD_GROUP,
  addItem,
  addRuleRef,
  cellId,
  cellText,
  MEMO,
  move,
  removeItem,
  rowsOf,
  setValue,
  step,
  titleRef,
  valueOf,
  type GridLine,
} from './romajiGrid';

const line = (key: number, keys: string[], outputs: string[], pendings = keys.map(() => '')): GridLine => ({
  key,
  keys,
  confirmed: keys.map(() => ''),
  readings: keys.map(() => ''),
  outputs,
  pendings,
});
const ids = (rows: ReturnType<typeof rowsOf>) => rows.map((row) => row.map(cellId));

describe('セルの並び', () => {
  it('1 行は、キー・出力・次の入力の段で、項目ごとに 1 つずつ', () => {
    expect(ids(rowsOf(line(1, ['KA'], ['か'])))).toEqual([['1:keys:0'], ['1:outputs:0'], ['1:pendings:0']]);
    expect(ids(rowsOf(line(2, ['SA', 'SI'], ['さ', 'し'])))).toEqual([
      ['2:keys:0', '2:keys:1'],
      ['2:outputs:0', '2:outputs:1'],
      ['2:pendings:0', '2:pendings:1'],
    ]);
  });

  it('確定文字を開いた行は、キー・確定文字・読み・出力の段', () => {
    expect(ids(rowsOf(line(1, ['CN'], ['']), false, false, true))).toEqual([['1:keys:0'], ['1:confirmed:0'], ['1:readings:0'], ['1:outputs:0']]);
    expect(ids(rowsOf(line(1, ['CN'], ['']), false, true, true))).toEqual([
      ['1:keys:0', '1:addItem:0'],
      ['1:confirmed:0'],
      ['1:readings:0'],
      ['1:outputs:0', '1:addPending:0'],
    ]);
  });

  it('次の入力を開いていない行は、キーと出力の段だけ', () => {
    expect(ids(rowsOf(line(2, ['SA', 'SI'], ['さ', 'し']), false))).toEqual([['2:keys:0', '2:keys:1'], ['2:outputs:0', '2:outputs:1']]);
  });

  it('上下の矢印で、メモやグループの名前を出入りできる', () => {
    const rows = [[MEMO], [titleRef(7)], ...rowsOf(line(1, ['KA', 'KI'], ['か', 'き']), false)];
    expect(cellId(move(rows, rows[0][0], 'down'))).toBe('7:title:0');
    expect(cellId(move(rows, rows[1][0], 'down'))).toBe('1:keys:0');
    expect(cellId(move(rows, rows[3][1], 'up'))).toBe('1:keys:1');
    expect(cellId(move(rows, rows[2][1], 'up'))).toBe('7:title:0');
    expect(cellId(move(rows, rows[0][0], 'up'))).toBe('0:memo:0'); // 一番上では動かない
  });

  it('矢印は隣のセルへ。端では動かず、上下は同じ項目の次の段へ（行をまたぐときは近い項目へ）', () => {
    const rows = [...rowsOf(line(1, ['KA'], ['か'])), ...rowsOf(line(2, ['SA', 'SI', 'SU'], ['さ', 'し', 'す']))];
    expect(cellId(move(rows, rows[0][0], 'left'))).toBe('1:keys:0');
    expect(cellId(move(rows, rows[0][0], 'down'))).toBe('1:outputs:0');
    expect(cellId(move(rows, rows[2][0], 'down'))).toBe('2:keys:0');
    expect(cellId(move(rows, rows[3][1], 'right'))).toBe('2:keys:2');
    expect(cellId(move(rows, rows[3][2], 'down'))).toBe('2:outputs:2');
    expect(cellId(move(rows, rows[3][2], 'up'))).toBe('1:pendings:0'); // 項目が 1 つの行へは、その 1 つ
    expect(cellId(move(rows, rows[5][0], 'down'))).toBe('2:pendings:0');
    // Tab・Enter は読む順
    expect(cellId(step(rows, rows[1][0], 1))).toBe('1:pendings:0');
    expect(cellId(step(rows, rows[0][0], -1))).toBe('1:keys:0');
    expect(cellId(step(rows, rows[3][0], 1))).toBe('2:keys:1');
  });

  it('ボタンを含めた並びでも矢印キーで「項目を足す」「次の入力を足す」「行を追加」「グループを追加」へ移れる', () => {
    const rows = [
      [titleRef(7)],
      ...rowsOf(line(1, ['KA', 'KI'], ['か', 'き']), false, true),
      [addRuleRef(7)],
      [ADD_GROUP],
    ];
    // 行末の右が「項目を足す」「確定文字を足す」、その下が「次の入力を足す」
    expect(cellId(move(rows, rows[1][1], 'right'))).toBe('1:addItem:0');
    expect(cellId(move(rows, rows[1][2], 'right'))).toBe('1:addConfirmed:0');
    expect(cellId(move(rows, rows[1][3], 'down'))).toBe('1:addPending:0');
    expect(cellId(move(rows, rows[1][2], 'down'))).toBe('1:addPending:0');
    expect(cellId(move(rows, rows[2][2], 'left'))).toBe('1:outputs:1');
    expect(cellId(move(rows, rows[2][2], 'up'))).toBe('1:addItem:0');
    // 出力の段から下へ「行を追加」、さらに下へ「グループを追加」
    expect(cellId(move(rows, rows[2][0], 'down'))).toBe('7:addRule:0');
    expect(cellId(move(rows, rows[3][0], 'down'))).toBe('0:addGroup:0');
    expect(cellId(move(rows, rows[4][0], 'up'))).toBe('7:addRule:0');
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
    setValue(l, 'pendings', 0, 'k');
    expect(l.pendings).toEqual(['k', '']);
  });
});

describe('項目', () => {
  it('足すと、対の出力・次の入力も空で足す。消すと、対のものも消える', () => {
    const l = line(1, ['KA'], ['か'], ['k']);
    addItem(l);
    expect([l.keys, l.outputs, l.pendings]).toEqual([['KA', ''], ['か', ''], ['k', '']]);
    expect([l.confirmed, l.readings]).toEqual([['', ''], ['', '']]);
    removeItem(l, 0);
    expect([l.keys, l.outputs, l.pendings]).toEqual([[''], [''], ['']]);
    removeItem(l, 0);
    expect(l.keys).toEqual([]);
  });
});
