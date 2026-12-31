// bindings.tsv の context とコマンドの、画面に出す名前。コマンドの意味は docs/keyevent.md。
import type { BindingContext } from './api';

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
