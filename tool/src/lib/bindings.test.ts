import { describe, expect, it } from 'vitest';
import { bindingTexts, commandLabel, CONTEXTS } from './bindings';

describe('bindings', () => {
  it('names the commands in Japanese and keeps unknown ones as they are', () => {
    expect(commandLabel('convert')).toBe('変換を始める (convert)');
    expect(commandLabel('something_new')).toBe('something_new');
  });

  it('lists the three contexts the core knows', () => {
    expect(CONTEXTS.map((c) => c.id)).toEqual(['input', 'conversion', 'imeoff']);
  });

  it('filters on the keys, the command and its Japanese name', () => {
    expect(bindingTexts('Ctrl>Delete', 'forget_last')).toEqual(['Ctrl>Delete', 'forget_last', '直前の学習を消す']);
  });
});
