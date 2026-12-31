// romaji.tsv のキー列（`ka`・`l>d`・`Shift>Left`・`Exclam`）と、画面に出す形・キー入力との対応。
// 書き方は docs/key-names.md。名前と文字の対応（`At` = `@`）は Rust（core の KEY_NAMES）から受け取る。

import type { KeyName } from './api';
export type { KeyName };

/** キー列。`seps[i]` は `tokens[i]` と `tokens[i + 1]` のあいだ: `''` 連続、`'+'` 順不同の同時、`'>'` この順 */
export type Keys = { tokens: string[]; seps: Sep[] };
export type Sep = '' | '+' | '>';

/** 1 つのキーの名前（`A`・`N1`・`F12`・`Exclam`）の形 */
const NAME = /^(?:N\d|F\d+|[A-Z][a-z]*)/;
/** 左右の付いた修飾キーの名前。大文字が 2 つ続くので、`>`・`+` の隣と、それだけのときのみ 1 つの名前 */
const SIDE = /^[LR](?:Shift|Ctrl|Alt|Win)/;
const SIDE_ONLY = /^[LR](?:Shift|Ctrl|Alt|Win)$/;

/** 書かれたキー列を正規の名前にする（core の `normalize_key` と同じ: `ka` は `KA`、`1` は `N1`） */
export function normalizeKey(text: string): string {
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

/** キー列を、キーの並びに分ける。`>`・`+` は、並べて書くより先につながる（`Ctrl>KCtrl>S` は `Ctrl>K` のあと `Ctrl>S`）。読めなければ null */
export function parseKeys(text: string): Keys | null {
  const normal = normalizeKey(text.trim());
  if (SIDE_ONLY.test(normal)) return { tokens: [normal], seps: [] };
  const tokens: string[] = [];
  const seps: Sep[] = [];
  let joined: Sep = '';
  for (let at = 0; at < normal.length; ) {
    const c = normal[at];
    if (c === '+' || c === '>') {
      if (tokens.length === 0 || joined !== '') return null;
      joined = c;
      at++;
      continue;
    }
    const rest = normal.slice(at);
    const side = SIDE.exec(rest)?.[0];
    const name = side && (joined !== '' || /^[+>]/.test(rest.slice(side.length))) ? side : NAME.exec(rest)?.[0];
    if (!name) return null;
    if (tokens.length > 0) seps.push(joined);
    tokens.push(name);
    joined = '';
    at += name.length;
  }
  return joined === '' ? { tokens, seps } : null;
}

/** キーの並びを、ファイルに書く形にする（正規の名前: `KA`・`N1`・`CommaA`・`Shift>Left`） */
export function serializeKeys(keys: Keys): string {
  return keys.tokens.map((token, i) => (i === 0 ? '' : keys.seps[i - 1]) + token).join('');
}

/** 左右の付いた修飾キーを単独で並べると、2 つのキーに読まれる（`LShiftA` は L・Shift・A）。書けないときは、その名前 */
export function unwritableKey(keys: Keys): string | null {
  if (keys.tokens.length < 2) return null;
  return keys.tokens.find((t, i) => SIDE_ONLY.test(t) && !keys.seps[i - 1] && !keys.seps[i]) ?? null;
}

/** 打つ順の組に分ける（`Ctrl>K` と `Ctrl>S`）。組の中は、`tokens` の番号 */
export function strokesOf(keys: Keys): number[][] {
  const out: number[][] = [];
  keys.tokens.forEach((_, i) => {
    if (i > 0 && keys.seps[i - 1] !== '') out[out.length - 1].push(i);
    else out.push([i]);
  });
  return out;
}

/** 同じ組か比べるための形（`A+B` と `B+A` は同じ） */
function strokeIds(keys: Keys): string[] {
  return strokesOf(keys).map((stroke) =>
    stroke
      .map((i, at) => (at === 0 ? '' : keys.seps[i - 1]) + keys.tokens[i])
      .join('')
      .split('>')
      .map((stage) => stage.split('+').sort().join('+'))
      .join('>'),
  );
}

/**
 * `key` が動かない理由の割り当て。並びの先頭と同じ割り当てが `all` にあると、そちらが先に動く
 * （`G` があると `GG` は動かない）。動くなら null
 */
export function shadowedBy(all: readonly string[], key: string): string | null {
  const ids = (text: string): string[] => strokeIds(parseKeys(text) ?? { tokens: [], seps: [] });
  const own = ids(key);
  if (own.length < 2) return null;
  return (
    all.find((other) => {
      const head = ids(other);
      return head.length > 0 && head.length < own.length && head.every((stroke, i) => stroke === own[i]);
    }) ?? null
  );
}

/**
 * 文字変換表の打っても使われないキー列と、先に決まるキー列の組。`rules`（末尾の規則ではない規則のキー列）の
 * どれかが並びの先頭にあると、そのキー列がそろった時点で決まる（`TH` があると `THI` は使われない）
 */
export function unusedKeys(rules: readonly string[], keys: readonly string[]): Map<string, string> {
  const ids = (text: string): string[] => strokeIds(parseKeys(text) ?? { tokens: [], seps: [] });
  const decided = new Map<string, string>();
  for (const rule of rules) {
    const own = ids(rule);
    if (own.length > 0) decided.set(own.join(' '), rule);
  }
  const unused = new Map<string, string>();
  for (const key of keys) {
    const own = ids(key);
    for (let length = 1; length < own.length; length++) {
      const by = decided.get(own.slice(0, length).join(' '));
      if (by === undefined) continue;
      unused.set(key, by);
      break;
    }
  }
  return unused;
}

const SHOWN: Record<string, string> = { Up: '↑', Down: '↓', Left: '←', Right: '→', Pageup: 'PageUp', Pagedown: 'PageDown' };

/** 画面に出すキーの形（`At` は `@`、`N1` は `1`、`Up` は `↑`） */
export function showToken(token: string, names: readonly KeyName[]): string {
  const glyph = names.find((n) => n.name === token)?.glyph;
  if (glyph) return glyph;
  if (/^N\d$/.test(token)) return token[1];
  return SHOWN[token] ?? token;
}

/** 文にするときの文字変換表のキー列。1 キーずつ続けて押すものは、まとめて書く（`THI`） */
export function formatRuleKeys(text: string, names: readonly KeyName[]): string {
  const keys = parseKeys(text);
  if (!keys || keys.seps.some((sep) => sep !== '')) return formatKeys(text, names);
  return keys.tokens.map((token) => showToken(token, names)).join('');
}

/** 文にするときのキー列（`Ctrl>K → Ctrl>S`）。打つ順の区切りは、Fixplor と同じ `→` */
export function formatKeys(text: string, names: readonly KeyName[]): string {
  const keys = parseKeys(text);
  if (!keys) return text;
  return strokesOf(keys)
    .map((stroke) => stroke.map((i, at) => (at === 0 ? '' : keys.seps[i - 1]) + showToken(keys.tokens[i], names)).join(''))
    .join(' → ');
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

/** 選べるキーの名前（押せないキーを足すとき）: 名前の表のもの、F1〜F24 */
export function selectableNames(names: readonly KeyName[]): string[] {
  return [...names.map((n) => n.name), ...Array.from({ length: 24 }, (_, i) => `F${i + 1}`)];
}
