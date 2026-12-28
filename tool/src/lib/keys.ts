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

/** キーの並びを、ファイルに書く形にする（正規の名前: `KA`・`N1`・`CommaA`・`Shift>Left`） */
export function serializeKeys(keys: Keys): string {
  return keys.tokens.map((token, i) => (i === 0 ? '' : keys.seps[i - 1]) + token).join('');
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

/** 記録した `>` は `+`（順不同）に切り替えられ、もう一度で戻る。続けて押す（`''`）は切り替わらない */
export const toggleSep = (sep: Sep): Sep => (sep === '>' ? '+' : sep === '+' ? '>' : sep);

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
  ZenkakuHankaku: 'Zenhan',
  Hankaku: 'Zenhan',
  Zenkaku: 'Zenhan',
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
  // JIS 配列の「¥」キー（「ろ」キーは IntlRo で、`\` を出すので Backslash）
  if (e.code === 'IntlYen') return 'Yen';
  if (e.key.length === 1) {
    if (/^[a-zA-Z]$/.test(e.key)) return e.key.toUpperCase();
    if (/^\d$/.test(e.key)) return `N${e.key}`;
    if (e.key !== ' ') return names.find((n) => n.glyph === e.key)?.name ?? null;
  }
  if (/^F\d+$/.test(e.key)) return Number(e.key.slice(1)) <= 24 ? e.key : null;
  return SPECIAL[e.key] ?? null;
}

/** 名前に Shift が含まれているキー（記号）。Shift+2 の `@` は `At`。英字と数字の名前は Shift を含まない */
export const includesShift = (token: string, names: readonly KeyName[]): boolean =>
  names.some((n) => n.name === token && n.glyph !== null);

const isModifierName = (token: string): boolean => Object.values(MODIFIERS).includes(token);

type Held = { id: string; token: string; order: number; used: boolean; modifiers: Held[] };

/**
 * キーを押した・離したから、まとめて押されたキーの並びを決める。どのキーも、押しながら使うキーになれる。
 * IME の入力と同じに、離した順で決める（A↓B↓B↑A↑ は A>B、A↓B↓A↑B↑ は A と B の 2 回）。
 * Shift・Ctrl・Alt・Win を押しながらのキーは、押した時点で組になる（離す順は問わない）。
 */
export class KeyRecorder {
  private held: Held[] = [];
  private count = 0;

  /** `id` は物理キー（押したときと離したときで同じ）、`token` はキー名 */
  press(id: string, token: string, names: readonly KeyName[]): void {
    // 離したことが届かなかったキー（ウィンドウが外れたなど）は、押し直しで置き換える
    this.held = this.held.filter((h) => h.id !== id);
    const key: Held = { id, token, order: this.count++, used: false, modifiers: [] };
    if (!isModifierName(token)) {
      key.modifiers = this.held.filter((h) => isModifierName(h.token));
      for (const modifier of key.modifiers) modifier.used = true;
    }
    this.held.push(key);
  }

  /** 離したキーで決まる並び（押した順。最後が主のキー）。決まらないときは null */
  release(id: string, names: readonly KeyName[]): string[] | null {
    const at = this.held.findIndex((h) => h.id === id);
    if (at < 0) return null;
    const before = this.held.slice(0, at);
    const [key] = this.held.splice(at, 1);
    // 他のキーを押しながら使うキーに使ったものは、単独では入れない
    if (key.used) return null;
    for (const h of before) h.used = true;
    const tokens = [...new Set([...key.modifiers, ...before])]
      .sort((a, b) => a.order - b.order)
      .map((h) => h.token)
      // 文字に含まれている Shift は書かない（`Shift>At` ではなく `At`）。同じ名前のキーは 1 回
      .filter((t) => t !== key.token && !(t === 'Shift' && includesShift(key.token, names)));
    return [...new Set(tokens), key.token];
  }

  reset(): void {
    this.held = [];
  }
}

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
