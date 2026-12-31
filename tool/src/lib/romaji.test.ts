import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { LineText } from './api';

const none = { keys: [], outputs: [], pendings: [], options: [], comment: '', edited: false };
const comment = (text: string): LineText => ({ kind: 'comment', text, ...none });
const blank: LineText = { kind: 'blank', text: '', ...none };
const heading: LineText = { kind: 'heading', text: '[romaji]', ...none };
/** 規則行: キー・出力の項目（残す入力・オプションは任意） */
const rules = (text: string, keys: string[], outputs: string[], pendings: string[] = [], options: string[] = []): LineText => ({
  kind: 'rules',
  text,
  keys,
  outputs,
  pendings,
  options,
  comment: '',
  edited: false,
});

const file = (): LineText[] => [
  comment('# 文字変換表の例'),
  comment('# 2 行目は説明'),
  blank,
  heading,
  comment('# 基本'),
  rules('SA,SI さ,し', ['SA', 'SI'], ['さ', 'し']),
  rules('BB っ B', ['BB'], ['っ'], ['B']),
  blank,
  comment('# 拗音'),
  comment('# 補足'),
  rules('KYA きゃ', ['KYA'], ['きゃ']),
];

const api = vi.hoisted(() => ({
  romajiLoad: vi.fn(),
  romajiCheck: vi.fn(),
  romajiSave: vi.fn(),
  romajiKeyNames: vi.fn(),
  romajiStamp: vi.fn(),
  romajiTables: vi.fn(),
  romajiSelect: vi.fn(),
  reloadIme: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { romaji, titleOf, unusedOf } from './romaji.svelte';

describe('ローマ字表の編集', () => {
  beforeEach(async () => {
    api.romajiLoad.mockResolvedValue({ path: '/x/romaji.tsv', stamp: 'a', lines: file() });
    api.romajiStamp.mockResolvedValue('a');
    api.reloadIme.mockResolvedValue('done');
    api.romajiCheck.mockResolvedValue(null);
    api.romajiSave.mockResolvedValue(undefined);
    api.romajiKeyNames.mockResolvedValue([{ name: 'At', glyph: '@' }]);
    api.romajiTables.mockResolvedValue([
      { name: 'romaji.tsv', current: true },
      { name: 'kana.tsv', current: false },
    ]);
    api.romajiSelect.mockResolvedValue(undefined);
    romaji.filter = '';
    await romaji.load();
  });

  it('打っても使われないキー列を、行ごとに先に決まる規則でまとめる。末尾の規則は他の規則を止めない', () => {
    const lines = [
      rules('TH,TW ちょう,とい', ['TH', 'TW'], ['ちょう', 'とい']),
      rules('THI,THU,TWU,NA', ['THI', 'THU', 'TWU', 'NA'], ['てぃ', 'てゅ', 'とぅ', 'な']),
      { kind: 'section' as const, text: '[[final]]', ...none },
      rules('N ん', ['N'], ['ん']),
      rules('THN の', ['THN'], ['の']),
    ].map((l, key) => ({ ...l, key, confirmed: [], readings: [] }));
    expect(unusedOf(lines)).toEqual(
      new Map([
        [
          1,
          [
            { by: 'TH', keys: ['THI', 'THU'] },
            { by: 'TW', keys: ['TWU'] },
          ],
        ],
        [4, [{ by: 'TH', keys: ['THN'] }]],
      ]),
    );
  });

  it('shiftMode は、見出しの下の設定の行。無ければ見出しごと足す。消せる', () => {
    expect(romaji.shiftMode).toBe('');
    romaji.shiftMode = 'fallback';
    expect(romaji.lines.slice(3, 6).map((l) => [l.kind, l.text])).toEqual([
      ['heading', '[romaji]'],
      ['setting', 'shiftMode=fallback'],
      ['comment', '# 基本'],
    ]);
    expect(romaji.shiftMode).toBe('fallback');
    expect(romaji.dirty).toBe(true);
    romaji.shiftMode = 'strict';
    expect(romaji.lines.filter((l) => l.kind === 'setting').map((l) => l.text)).toEqual(['shiftMode=strict']);
    romaji.shiftMode = '';
    expect(romaji.lines.some((l) => l.kind === 'setting')).toBe(false);
    expect(romaji.dirty).toBe(false);
    romaji.undo();
    expect(romaji.shiftMode).toBe('strict');
  });

  it('見出しがない表では、shiftMode を足すと見出しをファイルの先頭に置く', async () => {
    api.romajiLoad.mockResolvedValue({ path: '/x', stamp: 'a', lines: [comment('# 基本'), rules('KA か', ['KA'], ['か'])] });
    await romaji.load();
    romaji.shiftMode = 'ignore';
    expect(romaji.lines.slice(0, 3).map((l) => l.kind)).toEqual(['heading', 'setting', 'blank']);
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual(['基本']);
  });

  it('使う表を選ぶと、settings.jsonc を書き換えて読み直す（IME は再起動しない）', async () => {
    expect(romaji.tables.map((t) => t.name)).toEqual(['romaji.tsv', 'kana.tsv']);
    expect(await romaji.select('kana.tsv')).toBe(true);
    expect(api.romajiSelect).toHaveBeenCalledWith('kana.tsv');
    expect(api.reloadIme).not.toHaveBeenCalled();
    expect(romaji.notice).toBe('表を切り替えました');
    api.romajiSelect.mockRejectedValue('読めません');
    expect(await romaji.select('x.tsv')).toBe(false);
    expect(romaji.error).toBe('読めません');
  });

  it('コメントを見出しにして、規則をまとまりにする。続くコメントは説明', () => {
    expect(romaji.groups.map((g) => [g.title && titleOf(g.title), g.notes.length, g.items.length])).toEqual([
      ['基本', 0, 2],
      ['拗音', 1, 1],
    ]);
    expect(romaji.ruleCount).toBe(4);
    expect(romaji.dirty).toBe(false);
  });

  it('[romaji] より上はメモ。直しても、# 付きのコメントとして見出しの前に保たれる', () => {
    expect(romaji.hasMemo).toBe(true);
    expect(romaji.memo).toBe('文字変換表の例\n2 行目は説明\n');
    expect(romaji.dirty).toBe(false);
    // メモはグループには数えない
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual(['基本', '拗音']);
    romaji.memo = '新しいメモ\n\n二段落\n\n';
    expect(romaji.memo).toBe('新しいメモ\n\n二段落\n\n'); // 入力中の末尾の空行を消さない
    expect(romaji.lines.slice(0, 6).map((l) => l.text)).toEqual(['# 新しいメモ', '', '# 二段落', '', '[romaji]', '# 基本']);
    expect(romaji.dirty).toBe(true);
    expect(romaji.ruleCount).toBe(4);
  });

  it('見出しの前にある規則は、見出しのないまとまりになる', async () => {
    api.romajiLoad.mockResolvedValue({ path: '/x', lines: [rules('KA か', ['KA'], ['か']), comment('# 次'), rules('KI き', ['KI'], ['き'])] });
    await romaji.load();
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual([null, '次']);
  });

  it('セルを変えると、その行が「書き直す」になり、保存できる状態になる', () => {
    const group = romaji.groups[0].items[0];
    expect(romaji.setCell(group, 'outputs', 1, 'シ')).toBe(true);
    expect(group.outputs).toEqual(['さ', 'シ']);
    expect(romaji.setCell(group, 'outputs', 1, 'シ')).toBe(false); // 同じなら何もしない
    expect(group.edited).toBe(true);
    expect(romaji.groups[0].items[1].edited).toBe(false);
    expect(romaji.dirty).toBe(true);
  });

  it('見出しの文字は、# を付けて書き戻す', () => {
    const title = romaji.groups[0].title!;
    romaji.setTitle(title, '基本の行');
    expect(title.text).toBe('# 基本の行');
    romaji.setTitle(title, '');
    expect(title.text).toBe('#');
  });

  it('最後の項目を消すと、その行ごとなくなる。ほかの項目は、行を保ったまま書き直す', () => {
    romaji.removeItem(romaji.groups[0].items[1], 0);
    expect(romaji.lines.some((l) => l.text === 'BB っ B')).toBe(false);
    expect(romaji.ruleCount).toBe(3);
    const group = romaji.groups[0].items[0];
    romaji.removeItem(group, 0);
    expect(group.keys).toEqual(['SI']);
    expect(group.outputs).toEqual(['し']);
    expect(group.edited).toBe(true);
  });

  it('項目を足すと、対の出力・次の入力も空で足り、読み込んだときにはキーごとに揃う', () => {
    const group = romaji.groups[0].items[0];
    // 次の入力を書いていない行は、空の次の入力をキーの数だけ持つ
    expect(group.pendings).toEqual(['', '']);
    expect(romaji.addItem(group)).toBe(2);
    expect(group.keys).toEqual(['SA', 'SI', '']);
    expect(group.outputs).toEqual(['さ', 'し', '']);
    expect(group.pendings).toEqual(['', '', '']);
  });

  it('元に戻す・やり直す。見出しの入力中は 1 回にまとめる', () => {
    const group = romaji.groups[0].items[0];
    expect(romaji.canUndo).toBe(false);
    romaji.setCell(group, 'outputs', 0, 'サ');
    romaji.setCell(group, 'pendings', 0, 'k');
    expect(romaji.canUndo).toBe(true);
    romaji.undo();
    expect(romaji.lines.find((l) => l.key === group.key)!.pendings).toEqual(['', '']);
    expect(romaji.lines.find((l) => l.key === group.key)!.outputs[0]).toBe('サ');
    romaji.undo();
    expect(romaji.dirty).toBe(false); // 最初に戻ると、変更なし
    expect(romaji.canUndo).toBe(false);
    romaji.redo();
    romaji.redo();
    expect(romaji.lines.find((l) => l.key === group.key)!.pendings[0]).toBe('k');
    expect(romaji.canRedo).toBe(false);
    // 新しい変更をすると、やり直しは消える
    romaji.undo();
    romaji.removeGroup(romaji.groups[1]);
    expect(romaji.canRedo).toBe(false);
    romaji.undo();
    expect(romaji.groups).toHaveLength(2);
    // 見出しの文字を続けて直しても、元に戻すのは 1 回
    const title = romaji.groups[0].title!;
    romaji.setTitle(title, 'あ');
    romaji.setTitle(title, 'あい');
    romaji.undo();
    expect(titleOf(romaji.groups[0].title!)).toBe('基本');
  });

  it('足したばかりの行・項目をやめると、足す前に戻り、やり直しにも残らない', () => {
    const added = romaji.addRule(romaji.groups[0]);
    expect(romaji.ruleCount).toBe(5);
    romaji.rollback();
    expect(romaji.lines.some((l) => l.key === added.key)).toBe(false);
    expect(romaji.canRedo).toBe(false);
    expect(romaji.dirty).toBe(false);
  });

  it('規則の追加は、そのまとまりの最後の規則の次に入る', () => {
    const added = romaji.addRule(romaji.groups[0]);
    expect(romaji.lines.indexOf(added)).toBe(romaji.lines.findIndex((l) => l.text === 'BB っ B') + 1);
    expect(added.edited).toBe(true);
    expect(romaji.groups[0].items).toHaveLength(3);
    // 規則のないまとまりには、見出しの次に入る
    api.romajiLoad.mockResolvedValue({ path: '/x', lines: [comment('# 空'), blank, comment('# 次')] });
    return romaji.load().then(() => {
      const empty = romaji.addRule(romaji.groups[0]);
      expect(romaji.lines.indexOf(empty)).toBe(1);
    });
  });

  it('グループを動かすと、見出し・説明・規則ごと移り、グループの間に空行が残る。元に戻せる', () => {
    const titles = () => romaji.groups.map((g) => g.title && titleOf(g.title));
    romaji.addGroup();
    expect(romaji.moveGroup(romaji.groups[2], 0)).toBe(true);
    expect(titles()).toEqual(['新しいグループ', '基本', '拗音']);
    expect(romaji.moveGroup(romaji.groups[2], 1)).toBe(true);
    expect(titles()).toEqual(['新しいグループ', '拗音', '基本']);
    // 拗音の説明・規則もいっしょに移る
    expect(romaji.groups[1].notes).toHaveLength(1);
    expect(romaji.groups[1].items.map((l) => l.text)).toEqual(['KYA きゃ']);
    expect(romaji.groups[2].items).toHaveLength(2);
    // 見出しの前には空行（ファイルの先頭のグループを除く）
    romaji.lines.forEach((l, i) => {
      if (l.kind === 'comment' && ['# 新しいグループ', '# 拗音', '# 基本'].includes(l.text) && i > 4) expect(romaji.lines[i - 1].kind).toBe('blank');
    });
    expect(romaji.moveGroup(romaji.groups[1], 1)).toBe(false);
    romaji.undo();
    romaji.undo();
    romaji.undo();
    expect(titles()).toEqual(['基本', '拗音']);
    expect(romaji.dirty).toBe(false);
  });

  it('見出しのない先頭のグループは動かせず、その前にも置けない', async () => {
    api.romajiLoad.mockResolvedValue({ path: '/x', stamp: 'a', lines: [rules('KA か', ['KA'], ['か']), blank, comment('# 次'), rules('KI き', ['KI'], ['き'])] });
    await romaji.load();
    expect(romaji.moveGroup(romaji.groups[1], 0)).toBe(false);
    expect(romaji.moveGroup(romaji.groups[0], 1)).toBe(false);
  });

  it('グループの追加は、ファイルの終わり。削除は、見出し・説明・規則と直前の空行ごと', () => {
    const title = romaji.addGroup();
    expect(romaji.lines[romaji.lines.length - 1]).toBe(title);
    expect(romaji.lines[romaji.lines.length - 2].kind).toBe('blank');
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual(['基本', '拗音', '新しいグループ']);
    romaji.removeGroup(romaji.groups[1]);
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual(['基本', '新しいグループ']);
    expect(romaji.lines.some((l) => l.text === 'KYA きゃ' || l.text === '# 補足')).toBe(false);
  });

  it('絞り込みでは、合う規則を持つ行だけを出す（キー名の大小文字・表示文字でも一致する）', async () => {
    romaji.filter = 'BB';
    expect(romaji.visible(romaji.groups[0]).map((l) => l.text)).toEqual(['BB っ B']);
    expect(romaji.visible(romaji.groups[1])).toEqual([]);
    romaji.filter = 'bb';
    expect(romaji.visible(romaji.groups[0]).map((l) => l.text)).toEqual(['BB っ B']);
    romaji.filter = 'sa';
    expect(romaji.visible(romaji.groups[0]).map((l) => l.text)).toEqual(['SA,SI さ,し']);

    api.romajiLoad.mockResolvedValue({
      path: '/x',
      stamp: 'a',
      lines: [comment('# 記号'), rules('At ＠', ['At'], ['＠']), rules('Shift>Left ←', ['Shift>Left'], ['←'])],
    });
    await romaji.load();
    romaji.filter = '@';
    expect(romaji.visible(romaji.groups[0]).map((l) => l.text)).toEqual(['At ＠']);
    romaji.filter = 'shift';
    expect(romaji.visible(romaji.groups[0]).map((l) => l.text)).toEqual(['Shift>Left ←']);
  });

  it('行を同じグループ内・別のグループへ並べ替えられ、元に戻せる', () => {
    const base = romaji.groups[0];
    const youon = romaji.groups[1];
    const [first, second] = base.items;
    expect(romaji.moveLine(first, base, 0)).toBe(false);
    expect(romaji.moveLine(first, base, 1)).toBe(true);
    expect(romaji.groups[0].items).toEqual([second, first]);
    expect(romaji.moveLine(first, youon, 0)).toBe(true);
    expect(romaji.groups[0].items).toEqual([second]);
    expect(romaji.groups[1].items.map((l) => l.text)).toEqual(['SA,SI さ,し', 'KYA きゃ']);
    romaji.undo();
    expect(romaji.groups[0].items).toEqual([second, first]);
    romaji.undo();
    expect(romaji.groups[0].items).toEqual([first, second]);
  });

  it('保存は、描画用の印を付けずに行を渡し、保存したら読み直す', async () => {
    romaji.groups[0].items[0].outputs[0] = 'サ';
    romaji.touch(romaji.groups[0].items[0]);
    expect(await romaji.save()).toBe(true);
    const sent = api.romajiSave.mock.calls[0][0] as Record<string, unknown>[];
    expect(Object.keys(sent[5]).sort()).toEqual(['comment', 'confirmed', 'edited', 'keys', 'kind', 'options', 'outputs', 'pendings', 'readings', 'text']);
    expect(api.romajiLoad).toHaveBeenCalledTimes(2);
  });

  it('保存しても IME は再起動しない（IME が自分で読み直す）', async () => {
    romaji.groups[0].items[0].outputs[0] = 'サ';
    romaji.touch(romaji.groups[0].items[0]);
    await romaji.save();
    expect(api.reloadIme).not.toHaveBeenCalled();
    expect(romaji.notice).toBe('保存しました');
  });

  it('直して元の値に戻すと、変更なしと見なす（保存できない）', () => {
    const l = romaji.groups[0].items[0];
    expect(romaji.setCell(l, 'outputs', 0, 'サ')).toBe(true);
    expect(romaji.dirty).toBe(true);
    expect(romaji.setCell(l, 'outputs', 0, 'さ')).toBe(true);
    expect(l.edited).toBe(true);
    expect(romaji.dirty).toBe(false);
  });

  it('外でファイルが変わったとき、編集中でなければ読み直し、編集中なら知らせるだけ', async () => {
    await romaji.syncOutside();
    expect(api.romajiLoad).toHaveBeenCalledTimes(1); // 変わっていない: beforeEach の読み込みだけ
    api.romajiStamp.mockResolvedValue('b');
    await romaji.syncOutside();
    expect(api.romajiLoad).toHaveBeenCalledTimes(2);
    expect(romaji.notice).toContain('外で変更');
    romaji.setCell(romaji.groups[0].items[0], 'outputs', 0, 'サ');
    api.romajiStamp.mockResolvedValue('c');
    await romaji.syncOutside();
    expect(romaji.external).toBe(true);
    expect(romaji.groups[0].items[0].outputs[0]).toBe('サ'); // 編集中の変更は消えない
    expect(await romaji.changedOutside()).toBe(true);
  });

  it('保存できない理由があるときは、保存しない', async () => {
    api.romajiCheck.mockResolvedValue('romaji.tsv:3: write a key');
    expect(await romaji.save()).toBe(false);
    expect(api.romajiSave).not.toHaveBeenCalled();
    expect(romaji.error).toContain('write a key');
  });

  describe('末尾の規則', () => {
    const section: LineText = { kind: 'section', text: '[[final]]', ...none, inherited: ['N ん'] };
    const withEnd = () => [...file(), section, rules('N ん', ['N'], ['ん'])];
    beforeEach(async () => {
      api.romajiLoad.mockResolvedValue({ path: '/x/romaji.tsv', stamp: 'a', lines: withEnd() });
      await romaji.load();
    });

    it('グループに入れず、別に見せる。行とグループは末尾の規則の前に足す', () => {
      expect(romaji.groups.flatMap((g) => g.items.map((l) => l.text))).toEqual(['SA,SI さ,し', 'BB っ B', 'KYA きゃ']);
      expect(romaji.end.items.map((l) => l.text)).toEqual(['N ん']);
      romaji.addGroup();
      romaji.addRule(romaji.groups[2]);
      expect(romaji.lines.slice(-5).map((l) => l.kind)).toEqual(['blank', 'comment', 'rules', 'section', 'rules']);
      expect(romaji.moveGroup(romaji.groups[2], 0)).toBe(true);
      expect(romaji.lines.slice(-2).map((l) => l.kind)).toEqual(['section', 'rules']);
      expect(romaji.end.items.map((l) => l.text)).toEqual(['N ん']);
      romaji.addRule(romaji.end);
      expect(romaji.lines.at(-1)?.keys).toEqual(['']);
      expect(romaji.end.items).toHaveLength(2);
    });

    it('末尾の規則がないときは、見出しの下に足す。保存には inherited も渡す', async () => {
      api.romajiLoad.mockResolvedValue({ path: '/x/romaji.tsv', stamp: 'a', lines: [...file(), { ...section, inherited: [] }] });
      await romaji.load();
      expect(romaji.end.items).toEqual([]);
      romaji.addRule(romaji.end);
      expect(romaji.lines.slice(-2).map((l) => l.kind)).toEqual(['section', 'rules']);
      await romaji.save();
      const sent = api.romajiSave.mock.calls[0][0] as LineText[];
      expect(sent.find((l) => l.kind === 'section')?.inherited).toEqual([]);
    });

    it('以前の版が残した編集を戻しても、末尾の規則は残る', async () => {
      await romaji.restoreEdits({ lines: file(), stamp: 'a' });
      expect(romaji.end.items.map((l) => l.text)).toEqual(['N ん']);
      expect(romaji.ruleCount).toBe(5);
    });
  });
});
