import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { LineText } from './api';

const rule = (key: string, output: string, pending = '', options = '') => ({ key, output, pending, options });
const comment = (text: string): LineText => ({ kind: 'comment', text, section: '', rules: [], edited: false });
const blank: LineText = { kind: 'blank', text: '', section: '', rules: [], edited: false };
const section = (name: string): LineText => ({ kind: 'section', text: name, section: '', rules: [], edited: false });
const rules = (text: string, ...rs: ReturnType<typeof rule>[]): LineText => ({ kind: 'rules', text, section: 'romaji', rules: rs, edited: false });

const file = (): LineText[] => [
  comment('# head'),
  section('romaji'),
  rules('s(a, i) (さ, し)', rule('sa', 'さ'), rule('si', 'し')),
  rules('bb っ b', rule('bb', 'っ', 'b')),
  blank,
  section('final'),
  rules('n ん', rule('n', 'ん')),
];

const api = vi.hoisted(() => ({
  romajiLoad: vi.fn(),
  romajiCheck: vi.fn(),
  romajiSave: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { romaji } from './romaji.svelte';

describe('ローマ字表の編集', () => {
  beforeEach(async () => {
    api.romajiLoad.mockResolvedValue({ path: '/x/romaji.tsv', lines: file() });
    api.romajiCheck.mockResolvedValue(null);
    api.romajiSave.mockResolvedValue(undefined);
    romaji.filter = '';
    await romaji.load();
  });

  it('見出しごとのまとまりにして、規則を数える', () => {
    expect(romaji.blocks.map((b) => b.name)).toEqual(['romaji', 'romaji', 'final']);
    // 先頭（見出しの前）はコメントだけで、規則を持たない
    expect(romaji.blocks[0].hasRules).toBe(false);
    expect(romaji.ruleCount).toBe(4);
    expect(romaji.dirty).toBe(false);
  });

  it('規則の欄を変えると、その行が「書き直す」になり、保存できる状態になる', () => {
    const group = romaji.lines[2];
    group.rules[1].output = 'シ';
    romaji.touch(group);
    expect(group.edited).toBe(true);
    expect(romaji.lines[3].edited).toBe(false);
    expect(romaji.dirty).toBe(true);
  });

  it('最後の規則を消すと、その行ごとなくなる', () => {
    romaji.remove(romaji.lines[3], 0);
    expect(romaji.lines.some((l) => l.text === 'bb っ b')).toBe(false);
    expect(romaji.ruleCount).toBe(3);
    // グループの1つを消しても、行は残り、書き直しになる
    const group = romaji.lines[2];
    romaji.remove(group, 0);
    expect(group.rules.map((r) => r.key)).toEqual(['si']);
    expect(group.edited).toBe(true);
  });

  it('規則の追加は、その見出しのまとまりの最後（空行の前）に入る', () => {
    romaji.add('romaji');
    const at = romaji.lines.findIndex((l) => l.kind === 'rules' && l.rules[0].key === '' && l.section === 'romaji');
    expect(at).toBe(4);
    expect(romaji.lines[at].edited).toBe(true);
    expect(romaji.lines[at + 1].kind).toBe('blank');
    romaji.add('final');
    expect(romaji.lines[romaji.lines.length - 1].section).toBe('final');
  });

  it('絞り込みでは、合う規則を持つ行だけを出し、コメントは出さない', () => {
    romaji.filter = 'bb';
    const shown = romaji.blocks.flatMap((b) => romaji.visible(b));
    expect(shown.map((l) => l.text)).toEqual(['bb っ b']);
  });

  it('保存は、描画用の印を付けずに行を渡し、保存したら読み直す', async () => {
    romaji.lines[2].rules[0].output = 'サ';
    romaji.touch(romaji.lines[2]);
    expect(await romaji.save()).toBe(true);
    const sent = api.romajiSave.mock.calls[0][0] as Record<string, unknown>[];
    expect(Object.keys(sent[2]).sort()).toEqual(['edited', 'kind', 'rules', 'section', 'text']);
    expect(api.romajiLoad).toHaveBeenCalledTimes(2);
  });

  it('保存できない理由があるときは、保存しない', async () => {
    api.romajiCheck.mockResolvedValue('romaji.tsv:3: write a key');
    expect(await romaji.save()).toBe(false);
    expect(api.romajiSave).not.toHaveBeenCalled();
    expect(romaji.error).toContain('write a key');
  });
});
