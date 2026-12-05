import { describe, expect, it } from 'vitest';
import {
  appendKeys,
  dropLast,
  isCharacter,
  mixesSeparators,
  normalizeKey,
  parseKeys,
  serializeKeys,
  showToken,
  tokenOf,
  type KeyName,
} from './keys';

const names: KeyName[] = [
  { name: 'At', glyph: '@' },
  { name: 'Exclam', glyph: '!' },
  { name: 'Comma', glyph: ',' },
  { name: 'Space', glyph: null },
  { name: 'Shift', glyph: null },
];
const ev = (key: string, code = '') => ({ key, code });

describe('キー列の書き方', () => {
  it('core の normalize_key と同じに、英小文字と数字を正規の名前にする', () => {
    for (const [text, expected] of [
      ['ka', 'KA'],
      ['KA', 'KA'],
      ['Exclam', 'Exclam'],
      ['nQuote', 'NQuote'],
      ['F12', 'F12'],
      ['F1N2', 'F1N2'],
      ['f1', 'FN1'],
      ['1', 'N1'],
      ['l>d', 'L>D'],
      ['Shift>Left', 'Shift>Left'],
      ['a+b', 'A+B'],
    ]) {
      expect(normalizeKey(text), text).toBe(expected);
    }
  });

  it('キーの並びと区切りに分ける', () => {
    expect(parseKeys('ka')).toEqual({ tokens: ['K', 'A'], seps: [''] });
    expect(parseKeys('CommaA')).toEqual({ tokens: ['Comma', 'A'], seps: [''] });
    expect(parseKeys('F1N2')).toEqual({ tokens: ['F1', 'N2'], seps: [''] });
    expect(parseKeys('l>d')).toEqual({ tokens: ['L', 'D'], seps: ['>'] });
    expect(parseKeys('Shift>Left')).toEqual({ tokens: ['Shift', 'Left'], seps: ['>'] });
    expect(parseKeys('a+b>c')).toEqual({ tokens: ['A', 'B', 'C'], seps: ['+', '>'] });
    expect(parseKeys('')).toEqual({ tokens: [], seps: [] });
    expect(parseKeys('ka+b')).toBeNull(); // 連続と組み合わせは混ぜられない
    expect(parseKeys('k a')).toBeNull();
  });

  it('書き戻しは、読み直すと同じキー列になる（英字と数字は短く書く）', () => {
    for (const text of ['ka', 'CommaA', 'kComma', 'l>d', 'Shift>Left', 'a+b', '1', 'F1N2', 'nMinus', 'Ctrl>Shift>j']) {
      const keys = parseKeys(text)!;
      const written = serializeKeys(keys);
      expect(parseKeys(written), `${text} → ${written}`).toEqual(keys);
    }
    // 正規の名前（大文字。小文字で読んでも大文字で書く）
    expect(serializeKeys(parseKeys('ka')!)).toBe('KA');
    expect(serializeKeys(parseKeys('l>d')!)).toBe('L>D');
    expect(serializeKeys(parseKeys('CommaA')!)).toBe('CommaA');
    expect(serializeKeys(parseKeys('12')!)).toBe('N1N2');
    expect(serializeKeys(parseKeys('ExclamN1')!)).toBe('ExclamN1');
  });

  it('連続と、同時・順番は混ぜられない', () => {
    expect(mixesSeparators({ tokens: ['A', 'B', 'C'], seps: ['', '+'] })).toBe(true);
    expect(mixesSeparators({ tokens: ['A', 'B', 'C'], seps: ['+', '>'] })).toBe(false);
  });
});

describe('画面に出す形', () => {
  it('記号は文字、数字は数字、矢印は矢印で出す', () => {
    expect(showToken('At', names)).toBe('@');
    expect(showToken('Exclam', names)).toBe('!');
    expect(showToken('N1', names)).toBe('1');
    expect(showToken('Up', names)).toBe('↑');
    expect(showToken('K', names)).toBe('K');
    expect(showToken('Space', names)).toBe('Space');
  });
});

describe('押したキー', () => {
  it('文字は、押した文字で名前を決める', () => {
    expect(tokenOf(ev('a', 'KeyA'), names)).toBe('A');
    expect(tokenOf(ev('A', 'KeyA'), names)).toBe('A');
    expect(tokenOf(ev('5', 'Digit5'), names)).toBe('N5');
    expect(tokenOf(ev('@', 'Digit2'), names)).toBe('At');
    expect(tokenOf(ev(',', 'Comma'), names)).toBe('Comma');
    expect(tokenOf(ev('é'), names)).toBeNull();
  });

  it('名前のあるキー', () => {
    expect(tokenOf(ev('Enter'), names)).toBe('Enter');
    expect(tokenOf(ev('ArrowLeft'), names)).toBe('Left');
    expect(tokenOf(ev('PageUp'), names)).toBe('Pageup');
    expect(tokenOf(ev(' ', 'Space'), names)).toBe('Space');
    expect(tokenOf(ev('F12'), names)).toBe('F12');
    expect(tokenOf(ev('F25'), names)).toBeNull();
    expect(tokenOf(ev('Convert'), names)).toBe('Henkan');
    expect(tokenOf(ev('\\', 'IntlBackslash'), names)).toBe('Intlbackslash');
    expect(tokenOf(ev('\\', 'IntlYen'), names)).toBe('Yen');
    expect(tokenOf(ev('Shift', 'ShiftLeft'), names)).toBeNull();
  });

  it('文字が出るキーは、Shift を含んでいる', () => {
    expect(isCharacter('A', names)).toBe(true);
    expect(isCharacter('At', names)).toBe(true);
    expect(isCharacter('N1', names)).toBe(true);
    expect(isCharacter('Left', names)).toBe(false);
    expect(isCharacter('Space', names)).toBe(false);
  });

  it('足すときは、すでにあるキーと連続でつなぎ、修飾キーとは > でつなぐ', () => {
    let keys = appendKeys({ tokens: [], seps: [] }, ['K']);
    keys = appendKeys(keys, ['A']);
    expect(serializeKeys(keys)).toBe('KA');
    keys = appendKeys(keys, ['Shift', 'Left']);
    expect(keys.seps).toEqual(['', '', '>']);
    expect(dropLast(keys).tokens).toEqual(['K', 'A', 'Shift']);
  });
});
