// bindings.tsv の context とコマンドの、画面に出す名前。コマンドの意味は docs/keyevent.md。
import type { BindingContext } from './api';

export const CONTEXTS: { id: BindingContext; title: string; hint: string }[] = [
  { id: 'input', title: '入力中（input）', hint: 'ひらがなを入力しているあいだ（まだ変換していないとき）の割り当てです。' },
  { id: 'conversion', title: '文節編集中（conversion）', hint: '変換を始めて、文節を選んでいるあいだの割り当てです。' },
  { id: 'imeoff', title: 'IMEオフ（imeoff）', hint: 'IMEがオフのときの割り当てです。IMEオンに戻すキーなどを書きます。' },
];

const LABELS: Record<string, string> = {
  convert: '変換を始める',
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
  forget_candidate: '候補の学習を消す',
  forget_last: '直前の学習を消す',
  register_word: '単語登録',
};

/** コマンドの、画面に出す名前（`変換を始める (convert)`）。知らないコマンドは名前のまま */
export function commandLabel(name: string): string {
  const label = LABELS[name];
  return label ? `${label} (${name})` : name;
}

/** 絞り込みに使う文字列（キー・コマンドの名前と日本語の名前） */
export function bindingTexts(keys: string, command: string): string[] {
  return [keys, command, LABELS[command] ?? ''];
}
