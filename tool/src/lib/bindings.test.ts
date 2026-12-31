import { describe, expect, it } from 'vitest';
import { bindingTexts, commandLabel, CONTEXTS } from './bindings';

describe('bindings', () => {
  it('names the commands in Japanese and keeps unknown ones as they are', () => {
    expect(commandLabel('convert')).toBe('変換を開始 (convert)');
    expect(commandLabel('something_new')).toBe('something_new');
    expect(commandLabel('mode:math')).toBe('モード「math」 (mode:math)');
    expect(commandLabel('mode_once:greek_math')).toBe('1 回のモード「greek_math」 (mode_once:greek_math)');
    expect(commandLabel('mode_off')).toBe('モードの終了 (mode_off)');
    expect(commandLabel('candidate_10')).toBe('10 番目の候補 (candidate_10)');
  });

  it('lists the three contexts the core knows', () => {
    expect(CONTEXTS.map((c) => c.id)).toEqual(['input', 'conversion', 'imeoff']);
  });

  it('filters on the keys, the command and its Japanese name', () => {
    expect(bindingTexts('Ctrl>Delete', 'forget_last')).toEqual(['Ctrl>Delete', 'forget_last', '直前の学習を削除']);
  });
});
