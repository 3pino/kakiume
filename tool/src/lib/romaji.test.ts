import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { LineText } from './api';

const rule = (key: string, output: string, pending = '', options = '') => ({ key, output, pending, options });
const comment = (text: string): LineText => ({ kind: 'comment', text, rules: [], edited: false });
const blank: LineText = { kind: 'blank', text: '', rules: [], edited: false };
const heading: LineText = { kind: 'heading', text: '[romaji]', rules: [], edited: false };
const rules = (text: string, ...rs: ReturnType<typeof rule>[]): LineText => ({ kind: 'rules', text, rules: rs, edited: false });

const file = (): LineText[] => [
  comment('# 文字変換表の例'),
  comment('# 2 行目は説明'),
  blank,
  heading,
  comment('# 基本'),
  rules('s(a, i) (さ, し)', rule('sa', 'さ'), rule('si', 'し')),
  rules('bb っ b', rule('bb', 'っ', 'b')),
  blank,
  comment('# 拗音'),
  comment('# 補足'),
  rules('kya きゃ', rule('kya', 'きゃ')),
];

const api = vi.hoisted(() => ({
  romajiLoad: vi.fn(),
  romajiCheck: vi.fn(),
  romajiSave: vi.fn(),
  romajiKeyNames: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { romaji, titleOf } from './romaji.svelte';

describe('ローマ字表の編集', () => {
  beforeEach(async () => {
    api.romajiLoad.mockResolvedValue({ path: '/x/romaji.tsv', lines: file() });
    api.romajiCheck.mockResolvedValue(null);
    api.romajiSave.mockResolvedValue(undefined);
    api.romajiKeyNames.mockResolvedValue([{ name: 'At', glyph: '@' }]);
    romaji.filter = '';
    await romaji.load();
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
    api.romajiLoad.mockResolvedValue({ path: '/x', lines: [rules('ka か', rule('ka', 'か')), comment('# 次'), rules('ki き', rule('ki', 'き'))] });
    await romaji.load();
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual([null, '次']);
  });

  it('規則の欄を変えると、その行が「書き直す」になり、保存できる状態になる', () => {
    const group = romaji.groups[0].items[0];
    group.rules[1].output = 'シ';
    romaji.touch(group);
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

  it('最後の規則を消すと、その行ごとなくなる', () => {
    romaji.removeRule(romaji.groups[0].items[1], 0);
    expect(romaji.lines.some((l) => l.text === 'bb っ b')).toBe(false);
    expect(romaji.ruleCount).toBe(3);
    // グループの1つを消しても、行は残り、書き直しになる
    const group = romaji.groups[0].items[0];
    romaji.removeRule(group, 0);
    expect(group.rules.map((r) => r.key)).toEqual(['si']);
    expect(group.edited).toBe(true);
  });

  it('規則の追加は、そのまとまりの最後の規則の次に入る', () => {
    const added = romaji.addRule(romaji.groups[0]);
    expect(romaji.lines.indexOf(added)).toBe(romaji.lines.findIndex((l) => l.text === 'bb っ b') + 1);
    expect(added.edited).toBe(true);
    expect(romaji.groups[0].items).toHaveLength(3);
    // 規則のないまとまりには、見出しの次に入る
    api.romajiLoad.mockResolvedValue({ path: '/x', lines: [comment('# 空'), blank, comment('# 次')] });
    return romaji.load().then(() => {
      const empty = romaji.addRule(romaji.groups[0]);
      expect(romaji.lines.indexOf(empty)).toBe(1);
    });
  });

  it('グループの追加は、ファイルの終わり。削除は、見出し・説明・規則と直前の空行ごと', () => {
    const title = romaji.addGroup();
    expect(romaji.lines[romaji.lines.length - 1]).toBe(title);
    expect(romaji.lines[romaji.lines.length - 2].kind).toBe('blank');
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual(['基本', '拗音', '新しいグループ']);
    romaji.removeGroup(romaji.groups[1]);
    expect(romaji.groups.map((g) => g.title && titleOf(g.title))).toEqual(['基本', '新しいグループ']);
    expect(romaji.lines.some((l) => l.text === 'kya きゃ' || l.text === '# 補足')).toBe(false);
  });

  it('絞り込みでは、合う規則を持つ行だけを出す', () => {
    romaji.filter = 'bb';
    expect(romaji.visible(romaji.groups[0]).map((l) => l.text)).toEqual(['bb っ b']);
    expect(romaji.visible(romaji.groups[1])).toEqual([]);
  });

  it('保存は、描画用の印を付けずに行を渡し、保存したら読み直す', async () => {
    romaji.groups[0].items[0].rules[0].output = 'サ';
    romaji.touch(romaji.groups[0].items[0]);
    expect(await romaji.save()).toBe(true);
    const sent = api.romajiSave.mock.calls[0][0] as Record<string, unknown>[];
    expect(Object.keys(sent[5]).sort()).toEqual(['edited', 'kind', 'rules', 'text']);
    expect(api.romajiLoad).toHaveBeenCalledTimes(2);
  });

  it('保存できない理由があるときは、保存しない', async () => {
    api.romajiCheck.mockResolvedValue('romaji.tsv:3: write a key');
    expect(await romaji.save()).toBe(false);
    expect(api.romajiSave).not.toHaveBeenCalled();
    expect(romaji.error).toContain('write a key');
  });
});
