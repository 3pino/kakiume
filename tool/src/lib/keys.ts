// romaji.tsv のキー列（`ka`・`l>d`・`Shift>Left`・`Exclam`）と、画面に出す形・キー入力との対応。
// 書き方は docs/key-names.md。名前と文字の対応（`At` = `@`）は Rust（core の KEY_NAMES）から受け取る。

import type { KeyName } from './api';
export type { KeyName };

/** キー列。`seps[i]` は `tokens[i]` と `tokens[i + 1]` のあいだ: `''` 連続、`'+'` 順不同の同時、`'>'` この順 */
export type Keys = { tokens: string[]; seps: Sep[] };
export type Sep = '' | '+' | '>';

/** 1 つのキーの名前（`A`・`N1`・`F12`・`Exclam`）の形 */
const TOKEN = /N\d|F\d+|[A-Z][a-z]*/g;
const ONE_TOKEN = /^(?:N\d|F\d+|[A-Z][a-z]*)$/;

/** 書かれたキー列を正規の名前にする（core の `normalize_key` と同じ: `ka` は `KA`、`1` は `N1`） */
export function normalizeKey(text: string): string {
  const single = (token: string): string => {
    if (/^[a-z]$/.test(token)) return token.toUpperCase();
    if (/^\d$/.test(token)) return `N${token}`;
    return token;
  };
  if (/[+>]/.test(text)) {
    return text
      .split(/([+>])/)
      .map((part) => (part === '+' || part === '>' ? part : single(part)))
      .join('');
  }
  let out = '';
  // 名前（`Exclam`・`F12`）の中では、続く小文字と数字はその名前のもの
  let inName = false;
  let afterDigit = false;
  for (const c of text) {
    if (c >= 'A' && c <= 'Z') {
      inName = true;
      afterDigit = false;
      out += c;
    } else if (c >= 'a' && c <= 'z') {
      if (inName && !afterDigit) out += c;
      else {
        inName = false;
        afterDigit = false;
        out += c.toUpperCase();
      }
    } else if (c >= '0' && c <= '9') {
      if (inName) {
        afterDigit = true;
        out += c;
      } else out += `N${c}`;
    } else {
      inName = false;
      afterDigit = false;
      out += c;
    }
  }
  return out;
}

/** キー列を、キーの並びに分ける。読めなければ null */
export function parseKeys(text: string): Keys | null {
  const normal = normalizeKey(text.trim());
  if (normal === '') return { tokens: [], seps: [] };
  if (/[+>]/.test(normal)) {
    const parts = normal.split(/([+>])/);
    const tokens: string[] = [];
    const seps: Sep[] = [];
    for (let i = 0; i < parts.length; i++) {
      if (i % 2 === 0) {
        if (!ONE_TOKEN.test(parts[i])) return null;
        tokens.push(parts[i]);
      } else seps.push(parts[i] as Sep);
    }
    return { tokens, seps };
  }
  const tokens = normal.match(TOKEN) ?? [];
  if (tokens.join('') !== normal) return null;
  return { tokens, seps: tokens.slice(1).map(() => '') };
}

const isName = (token: string): boolean => token.length > 1 && !/^N\d$/.test(token);

/** キーの並びを、ファイルに書く形にする（英字と数字は `ka`・`1` のように短く。名前のあとでは正規の形） */
export function serializeKeys(keys: Keys): string {
  let out = '';
  keys.tokens.forEach((token, i) => {
    const sep = i === 0 ? '' : keys.seps[i - 1];
    // 名前（`Exclam`）の直後に小文字や数字を続けると、その名前の一部になってしまう
    const afterName = sep === '' && i > 0 && isName(keys.tokens[i - 1]);
    let text = token;
    if (!afterName) {
      if (/^[A-Z]$/.test(token)) text = token.toLowerCase();
      else if (/^N\d$/.test(token)) text = token[1];
    }
    out += sep + text;
  });
  return out;
}

/** 連続のキーと、同時・順番のキーは混ぜて書けない */
export function mixesSeparators(keys: Keys): boolean {
  return keys.seps.includes('') && keys.seps.some((s) => s !== '');
}

const SHOWN: Record<string, string> = { Up: '↑', Down: '↓', Left: '←', Right: '→', Pageup: 'PageUp', Pagedown: 'PageDown' };

/** 画面に出すキーの形（`At` は `@`、`N1` は `1`、`Up` は `↑`） */
export function showToken(token: string, names: readonly KeyName[]): string {
  const glyph = names.find((n) => n.name === token)?.glyph;
  if (glyph) return glyph;
  if (/^N\d$/.test(token)) return token[1];
  return SHOWN[token] ?? token;
}

/** 区切りの名前（ツールチップ） */
export const SEP_LABEL: Record<Sep, string> = {
  '': '続けて押す',
  '+': '同時に押す（順不同）',
  '>': 'この順に押す',
};

const SEP_ORDER: Sep[] = ['', '+', '>'];
export const nextSep = (sep: Sep): Sep => SEP_ORDER[(SEP_ORDER.indexOf(sep) + 1) % SEP_ORDER.length];

// ---- キーボードのイベント ----

export type KeyEventLike = { key: string; code: string };

const MODIFIERS: Record<string, string> = { Shift: 'Shift', Control: 'Ctrl', Alt: 'Alt', Meta: 'Win' };
const SPECIAL: Record<string, string> = {
  Enter: 'Enter',
  Backspace: 'Backspace',
  Escape: 'Escape',
  Esc: 'Escape',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Tab: 'Tab',
  Delete: 'Delete',
  Home: 'Home',
  End: 'End',
  PageUp: 'Pageup',
  PageDown: 'Pagedown',
  Insert: 'Insert',
  ' ': 'Space',
  Convert: 'Henkan',
  NonConvert: 'Muhenkan',
};

/** 修飾キー（Shift・Ctrl・Alt・Win）の名前。修飾キーでなければ null */
export function modifierOf(e: KeyEventLike): string | null {
  return MODIFIERS[e.key] ?? null;
}

/**
 * 押したキーの名前。文字は押した文字で決める（Shift+2 で `@` が出る配列では `At`）。
 * 修飾キーだけのとき・名前のないキーは null
 */
export function tokenOf(e: KeyEventLike, names: readonly KeyName[]): string | null {
  if (modifierOf(e)) return null;
  if (e.code === 'IntlBackslash') return 'Intlbackslash';
  if (e.key.length === 1) {
    if (/^[a-zA-Z]$/.test(e.key)) return e.key.toUpperCase();
    if (/^\d$/.test(e.key)) return `N${e.key}`;
    if (e.key !== ' ') return names.find((n) => n.glyph === e.key)?.name ?? null;
  }
  if (/^F\d+$/.test(e.key)) return Number(e.key.slice(1)) <= 24 ? e.key : null;
  return SPECIAL[e.key] ?? null;
}

/** 文字そのものが出るキー（Shift を押していても、その文字の名前だけで足りるもの） */
export const isCharacter = (token: string, names: readonly KeyName[]): boolean =>
  /^[A-Z]$/.test(token) || /^N\d$/.test(token) || names.some((n) => n.name === token && n.glyph !== null);

/**
 * キーを足す。`group` は同時に押された並び（修飾キー + キー）で、中は `>` でつなぐ。
 * すでにあるキーとは、`joiner`（既定は連続）でつなぐ
 */
export function appendKeys(keys: Keys, group: string[], joiner: Sep = ''): Keys {
  const tokens = [...keys.tokens];
  const seps = [...keys.seps];
  group.forEach((token, i) => {
    if (tokens.length > 0) seps.push(i === 0 ? joiner : '>');
    tokens.push(token);
  });
  return { tokens, seps };
}

/** 最後のキーを取り除く */
export function dropLast(keys: Keys): Keys {
  return { tokens: keys.tokens.slice(0, -1), seps: keys.seps.slice(0, -1) };
}

/** 選べるキーの名前（押せないキーを足すとき）: 名前の表のもの、F1〜F24 */
export function selectableNames(names: readonly KeyName[]): string[] {
  return [...names.map((n) => n.name), ...Array.from({ length: 24 }, (_, i) => `F${i + 1}`)];
}
