// bindings.tsv の context とコマンドの、画面に出す名前。コマンドの意味は docs/keyevent.md。
import type { BindingContext, BindingLineText } from './api';
import { parseKeys, serializeKeys, strokesOf } from './keys';

export const CONTEXTS: { id: BindingContext; title: string; hint: string }[] = [
  { id: 'input', title: '入力中（input）', hint: 'ひらがなを入力しているあいだ（まだ変換していないとき）の割り当てです。' },
  { id: 'conversion', title: '文節編集中（conversion）', hint: '文節の選択中の割り当てです。' },
  { id: 'imeoff', title: 'IMEオフ（imeoff）', hint: 'IMEがオフのときの割り当てです。IMEオンに戻すキーなどを書きます。' },
];

const LABELS: Record<string, string> = {
  convert: '変換を開始',
  candidate_next: '次の候補',
  candidate_prev: '前の候補',
  segment_shorter: '文節を縮める',
  segment_longer: '文節を伸ばす',
  focus_prev: '前の文節へ',
  focus_next: '次の文節へ',
  delete_char: '1文字削除',
  delete_all: '全部削除',
  ime_off: 'IMEオフ',
  ime_on: 'IMEオン',
  katakana: 'カタカナ',
  hiragana: 'ひらがな',
  half_katakana: '半角カタカナ',
  alphabet: '英字',
  half_alphabet: '半角英字',
  commit: '確定',
  cancel: '取り消し',
  modifiers_pass: '修飾キーをそのまま渡す',
  modifiers_hold: '修飾キーを保留する',
  forget_candidate: '候補の学習を削除',
  forget_last: '直前の学習を削除',
  register_word: '単語登録',
  mode_off: 'モードの終了',
};

// `candidate_1`〜`candidate_10`
function placeLabel(name: string): string | undefined {
  const found = /^candidate_([1-9]|10)$/.exec(name);
  return found ? `${found[1]} 番目の候補` : undefined;
}

// `mode:名前`・`mode_once:名前`
function modeLabel(name: string): string | undefined {
  const found = /^(mode|mode_once):(.+)$/.exec(name);
  if (!found) return undefined;
  return found[1] === 'mode' ? `モード「${found[2]}」` : `1 回のモード「${found[2]}」`;
}

const japanese = (name: string): string | undefined => LABELS[name] ?? placeLabel(name) ?? modeLabel(name);

/** コマンドの、画面に出す名前（`変換を開始 (convert)`）。知らないコマンドは名前のまま */
export function commandLabel(name: string): string {
  const label = japanese(name);
  return label ? `${label} (${name})` : name;
}

/** 絞り込みに使う文字列（キー・コマンドの名前と日本語の名前） */
export function bindingTexts(keys: string, command: string): string[] {
  return [keys, command, japanese(command) ?? ''];
}

/** `#+` の行のキー `-`: その番目の候補にはキーがない（画面には出さない） */
export const NO_KEY = '-';

/** 画面に出す行（ファイルの割り当てと、ファイルにない標準の番号キー） */
export const isRow = (line: BindingLineText): boolean =>
  (line.kind === 'binding' || line.kind === 'standard') && line.keys !== NO_KEY;

/** この版にあるコマンドか（モードの名前は問わない） */
export const knownCommand = (command: string, commands: readonly string[]): boolean =>
  commands.includes(command) || /^mode(_once)?:/.test(command);

// キー列の最初の組（正規の名前）
function firstStroke(text: string): string {
  const keys = parseKeys(text);
  if (!keys || keys.tokens.length === 0) return '';
  const stroke = strokesOf(keys)[0];
  return serializeKeys({ tokens: stroke.map((i) => keys.tokens[i]), seps: stroke.slice(0, -1).map((i) => keys.seps[i]) });
}

// その番目についてファイルが決めている行（キーなしを含む）
const states = (line: BindingLineText, command: string): boolean =>
  line.kind === 'binding' && line.context === 'conversion' && line.command === command;

/** 本体がこの標準のキーを効かせるか: ファイルがその番目について何も決めておらず、キーが別の割り当てに使われていない */
export const standardApplies = (
  lines: readonly BindingLineText[],
  standard: BindingLineText,
  commands: readonly string[],
): boolean =>
  !lines.some(
    (l) =>
      states(l, standard.command) ||
      (l.kind === 'binding' &&
        l.context === 'conversion' &&
        knownCommand(l.command, commands) &&
        firstStroke(l.keys) === standard.keys),
  );

/**
 * 標準の番号キーの行（`standard`。書き出さない）を、本体と同じ規則で合わせる。利用者が標準のキーに戻した行は、
 * `standard` に戻る。`lines` を書き換える
 */
export function settleStandard<T extends BindingLineText>(
  lines: T[],
  standard: readonly BindingLineText[],
  commands: readonly string[],
  make: (line: BindingLineText) => T,
): void {
  for (const row of standard) {
    const own = lines.filter((l) => states(l, row.command));
    if (own.length === 1 && own[0].edited && own[0].keys === row.keys) {
      Object.assign(own[0], { kind: 'standard', text: '', edited: false });
    }
    const wanted = standardApplies(lines, row, commands);
    const at = lines.findIndex((l) => l.kind === 'standard' && l.command === row.command);
    if (!wanted && at >= 0) lines.splice(at, 1);
    if (!wanted || at >= 0) continue;
    // 前の番目か、候補を動かす行の後ろへ。なければ conversion の行の後ろへ
    const place = (command: string) => Number(/^candidate_(\d+)$/.exec(command)?.[1] ?? NaN);
    const ownPlace = place(row.command);
    const conversion = (l: T) => (l.kind === 'binding' || l.kind === 'standard') && l.context === 'conversion';
    const after = (test: (l: T) => boolean) => lines.reduce((found, l, i) => (conversion(l) && test(l) ? i + 1 : found), -1);
    let insertAt = after((l) => /^candidate_(next|prev)$/.test(l.command) || place(l.command) < ownPlace);
    if (insertAt < 0) insertAt = after(() => true);
    if (insertAt < 0) insertAt = lines.length;
    lines.splice(insertAt, 0, make({ ...row }));
  }
}
