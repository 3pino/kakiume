import { describe, expect, it } from 'vitest';
import {
  appendKeys,
  formatKeys,
  formatRuleKeys,
  unusedKeys,
  includesShift,
  KeyRecorder,
  normalizeKey,
  parseKeys,
  serializeKeys,
  shadowedBy,
  toggleSep,
  showToken,
  tokenOf,
  unwritableKey,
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
      ['Ctrl>KCtrl>S', 'Ctrl>KCtrl>S'],
      ['Space>fs', 'Space>FS'],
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
    expect(parseKeys('k a')).toBeNull();
    expect(parseKeys('G>>G')).toBeNull();
    expect(parseKeys('GG>')).toBeNull();
  });

  it('`>` と `+` は、並べて書くより先につながる', () => {
    expect(parseKeys('Ctrl>KCtrl>S')).toEqual({ tokens: ['Ctrl', 'K', 'Ctrl', 'S'], seps: ['>', '', '>'] });
    expect(parseKeys('Space>FS')).toEqual({ tokens: ['Space', 'F', 'S'], seps: ['>', ''] });
    expect(parseKeys('ka+b')).toEqual({ tokens: ['K', 'A', 'B'], seps: ['', '+'] });
  });

  it('左右の付いた修飾キーは、それだけのときと `>`・`+` の隣のみ 1 つの名前（core と同じ）', () => {
    expect(parseKeys('LShift')).toEqual({ tokens: ['LShift'], seps: [] });
    expect(parseKeys('LShift>A')).toEqual({ tokens: ['LShift', 'A'], seps: ['>'] });
    expect(parseKeys('LShiftA')).toEqual({ tokens: ['L', 'Shift', 'A'], seps: ['', ''] });
    expect(unwritableKey({ tokens: ['LShift', 'A'], seps: [''] })).toBe('LShift');
    expect(unwritableKey({ tokens: ['LShift', 'A'], seps: ['>'] })).toBeNull();
    expect(unwritableKey({ tokens: ['LShift'], seps: [] })).toBeNull();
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

  it('並びの先頭と同じ割り当てがあると、動かない', () => {
    expect(shadowedBy(['G', 'GG'], 'GG')).toBe('G');
    expect(shadowedBy(['G', 'GG'], 'G')).toBeNull();
    expect(shadowedBy(['H', 'GH'], 'GH')).toBeNull();
    expect(shadowedBy(['Ctrl>K'], 'Ctrl>KCtrl>S')).toBe('Ctrl>K');
    expect(shadowedBy(['A+B'], 'B+AC')).toBe('A+B');
    expect(shadowedBy(['GG'], 'GGS')).toBe('GG');
  });

  it('文字変換表では、並びの先頭が別の規則だと使われない', () => {
    const rules = ['th', 'THI', 'THIN', 'ka', 'Space>F'];
    expect(unusedKeys(rules, ['TH', 'thi', 'THIN', 'KA', 'SA', 'Space>FS', 'T'])).toEqual(
      new Map([
        ['thi', 'th'],
        ['THIN', 'th'],
        ['Space>FS', 'Space>F'],
      ]),
    );
    expect(formatRuleKeys('thi', names)).toBe('THI');
    expect(formatRuleKeys('Ctrl>KCtrl>S', names)).toBe('Ctrl>K → Ctrl>S');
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

  it('打つ順の区切りは `→` で出す', () => {
    expect(formatKeys('GG', names)).toBe('G → G');
    expect(formatKeys('Ctrl>KCtrl>S', names)).toBe('Ctrl>K → Ctrl>S');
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

  it('記号は、名前に Shift を含んでいる', () => {
    expect(includesShift('At', names)).toBe(true);
    expect(includesShift('A', names)).toBe(false);
    expect(includesShift('N1', names)).toBe(false);
    expect(includesShift('Left', names)).toBe(false);
    expect(includesShift('Space', names)).toBe(false);
  });

  it('足すときは、すでにあるキーと連続でつなぎ、修飾キーとは > でつなぐ', () => {
    let keys = appendKeys({ tokens: [], seps: [] }, ['K']);
    keys = appendKeys(keys, ['A']);
    expect(serializeKeys(keys)).toBe('KA');
    keys = appendKeys(keys, ['Shift', 'Left']);
    expect(keys.seps).toEqual(['', '', '>']);
  });
});

describe('印の切り替え', () => {
  it('`>` は `+` に切り替わり、もう一度で戻る。続けて押す印は変わらない', () => {
    expect(toggleSep('>')).toBe('+');
    expect(toggleSep('+')).toBe('>');
    expect(toggleSep('')).toBe('');
  });
});

describe('押した・離した順', () => {
  // `A` は押す、`-A` は離す。決まった並びを `>` でつないで、順に返す
  const record = (events: string): string[] => {
    const recorder = new KeyRecorder();
    const out: string[] = [];
    for (const event of events.split(' ')) {
      if (event.startsWith('-')) {
        const group = recorder.release(event.slice(1), names);
        if (group) out.push(group.join('>'));
      } else recorder.press(event, event, names);
    }
    return out;
  };

  it('どのキーも、押しながら使うキーになれる', () => {
    const keys = ['A', 'N1', 'Comma', 'Space', 'Enter', 'Escape', 'Tab', 'Left', 'F1', 'Muhenkan', 'Shift', 'Ctrl', 'Alt', 'Win'];
    for (const held of keys) {
      for (const key of keys) {
        // Shift を押しながらの記号は、その記号の名前だけになる（下の試験）
        if (held === key || (held === 'Shift' && includesShift(key, names))) continue;
        expect(record(`${held} ${key} -${key} -${held}`), `${held}>${key}`).toEqual([`${held}>${key}`]);
      }
    }
  });

  it('押したまま、続けて使う', () => {
    expect(record('A B -B C -C -A')).toEqual(['A>B', 'A>C']);
    expect(record('A B C -C -B -A')).toEqual(['A>B>C']);
    expect(record('Ctrl K -K S -S -Ctrl')).toEqual(['Ctrl>K', 'Ctrl>S']);
  });

  it('先に押したキーを先に離したら、2 回になる（速く打つときの重なり）', () => {
    expect(record('A B -A -B')).toEqual(['A', 'B']);
    expect(record('Space A -Space -A')).toEqual(['Space', 'A']);
  });

  it('Shift・Ctrl・Alt・Win を押しながらのキーは、離す順を問わない', () => {
    expect(record('Ctrl K -Ctrl -K')).toEqual(['Ctrl>K']);
    expect(record('Ctrl A B -Ctrl -B -A')).toEqual(['Ctrl>A>B']);
  });

  it('1 つだけ押して離したキーは、そのキー', () => {
    for (const key of ['A', 'Enter', 'Escape', 'Shift']) expect(record(`${key} -${key}`)).toEqual([key]);
  });

  it('記号は Shift を書かず、英字は書く', () => {
    expect(record('Shift At -At -Shift')).toEqual(['At']);
    expect(record('Shift At -Shift -At')).toEqual(['At']);
    expect(record('Shift A -A -Shift')).toEqual(['Shift>A']);
  });

  it('離したことが届かなかったキーは、押し直しで置き換える', () => {
    expect(record('A A -A')).toEqual(['A']);
  });
});
