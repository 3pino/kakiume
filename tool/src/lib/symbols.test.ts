import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { SymbolLineText } from './api';

const row = (section: 'candidates' | 'autocursor' | 'pairs', text: string, items: string[]): SymbolLineText => ({
  kind: 'items',
  section,
  text,
  items,
  edited: false,
});

const sample = (): SymbolLineText[] => [
  { kind: 'comment', section: '', text: '# 記号に関するデータ', items: [], edited: false },
  { kind: 'blank', section: '', text: '', items: [], edited: false },
  { kind: 'heading', section: '', text: '[symbols]', items: [], edited: false },
  { kind: 'section', section: 'candidates', text: '[[candidates]]', items: [], edited: false },
  row('candidates', '！\t‼\t!', ['！', '‼', '!']),
  { kind: 'section', section: 'autocursor', text: '[[autocursor]]', items: [], edited: false },
  row('autocursor', '（c）\t(c)', ['（c）', '(c)']),
  { kind: 'section', section: 'pairs', text: '[[pairs]]', items: [], edited: false },
  row('pairs', '（\t）', ['（', '）']),
];

const api = vi.hoisted(() => ({
  symbolsLoad: vi.fn(),
  symbolsDefault: vi.fn(),
  symbolsCheck: vi.fn(),
  symbolsSave: vi.fn(),
  symbolsStamp: vi.fn(),
  symbolsOpen: vi.fn(),
  symbolsTables: vi.fn(),
  symbolsSelect: vi.fn(),
  symbolsEnable: vi.fn(),
  reloadIme: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { symbols } from './symbols.svelte';

describe('記号入力の編集', () => {
  beforeEach(async () => {
    api.symbolsLoad.mockResolvedValue({ path: '/x/symbols.tsv', stamp: 's1', lines: sample() });
    api.symbolsStamp.mockResolvedValue('s1');
    api.symbolsCheck.mockResolvedValue(null);
    api.symbolsSave.mockResolvedValue(undefined);
    api.symbolsDefault.mockResolvedValue(sample());
    api.symbolsTables.mockResolvedValue([
      { name: 'symbols.tsv', current: true },
      { name: 'symbols-alt.tsv', current: false },
    ]);
    api.symbolsSelect.mockResolvedValue(undefined);
    api.symbolsEnable.mockResolvedValue(undefined);
    api.reloadIme.mockResolvedValue('done');
    symbols.filter = '';
    await symbols.load();
  });

  it('セクションごとに絞り込み・追加・削除・元に戻すができる', () => {
    expect(symbols.disabled).toBe(false);
    expect(symbols.rowsOf('candidates')).toHaveLength(1);
    expect(symbols.rowsOf('autocursor')).toHaveLength(1);
    expect(symbols.rowsOf('pairs')).toHaveLength(1);

    const added = symbols.addRow('candidates');
    expect(symbols.rowsOf('candidates')).toHaveLength(2);
    expect(symbols.dirty).toBe(true);
    symbols.setItem(added, 0, '？');
    symbols.setItem(added, 1, '?');
    expect(symbols.rowsOf('candidates')[1].items).toEqual(['？', '?']);

    symbols.filter = '?';
    expect(symbols.rowsOf('candidates')).toHaveLength(1);
    expect(symbols.rowsOf('pairs')).toHaveLength(0);
    symbols.filter = '';

    symbols.removeRow(added);
    expect(symbols.rowsOf('candidates')).toHaveLength(1);
    symbols.undo();
    expect(symbols.rowsOf('candidates')).toHaveLength(2);
  });

  it('保存するとチェックと IME の再起動が走り、dirty が戻る', async () => {
    const line = symbols.rowsOf('candidates')[0];
    symbols.addItem(line);
    symbols.setItem(line, 3, '❗');
    expect(symbols.dirty).toBe(true);
    expect(await symbols.save()).toBe(true);
    expect(api.symbolsCheck).toHaveBeenCalled();
    expect(api.symbolsSave).toHaveBeenCalled();
    expect(api.reloadIme).toHaveBeenCalled();
    expect(symbols.dirty).toBe(false);
    expect(symbols.notice).toContain('保存しました');
  });

  it('無効状態のときは有効化コマンドで有効になる', async () => {
    api.symbolsLoad.mockResolvedValueOnce(null);
    await symbols.load();
    expect(symbols.disabled).toBe(true);

    expect(await symbols.enable()).toBe(true);
    expect(api.symbolsEnable).toHaveBeenCalled();
    expect(symbols.disabled).toBe(false);
    expect(symbols.notice).toContain('記号入力を有効にしました');
  });

  it('記号表を切り替えると選択・再読み込み・IME 再起動が走る', async () => {
    expect(symbols.tables).toEqual([
      { name: 'symbols.tsv', current: true },
      { name: 'symbols-alt.tsv', current: false },
    ]);
    api.symbolsTables.mockResolvedValueOnce([
      { name: 'symbols.tsv', current: false },
      { name: 'symbols-alt.tsv', current: true },
    ]);
    expect(await symbols.select('symbols-alt.tsv')).toBe(true);
    expect(api.symbolsSelect).toHaveBeenCalledWith('symbols-alt.tsv');
    expect(api.symbolsLoad).toHaveBeenCalledTimes(2);
    expect(api.reloadIme).toHaveBeenCalled();
    expect(symbols.notice).toContain('表を切り替えました');
  });
});
