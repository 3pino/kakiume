// Rust 側（src-tauri/src/commands.rs）の呼び出し。ファイルを読み書きするのは Rust だけ。
import { invoke } from '@tauri-apps/api/core';

export type Page = 'history' | 'dictionary' | 'romaji' | 'settings';

export type Paths = {
  settings: string | null;
  learning: string | null;
  userDictionary: string | null;
  dictionary: string | null;
  /** settings.lua を読めなかった理由 */
  error: string | null;
};

export type Start = {
  page: Page;
  /** `--register` のとき。単語を 1 つ登録する小さなウィンドウだけを出す */
  register: { reading: string; surface: string } | null;
  paths: Paths;
  posLabels: string[];
};

export type CommitPart = { reading: string; surface: string; manual: boolean };
export type CommitEntry = { before: string | null; reading: string; surface: string; manual: boolean };
export type Commit = { id: string; reading: string; surface: string; parts: CommitPart[]; entries: CommitEntry[] };
export type History = { commits: Commit[]; paused: boolean };

export type Word = { reading: string; surface: string; pos: string; comment: string };
export type UserDictionary = { words: Word[]; skipped: number };

/** 文字変換表の 1 規則。各欄はファイルに書かれたとおりの文字列（エスケープを含む） */
export type RuleText = { key: string; output: string; pending: string; options: string };
/** romaji.tsv の 1 行。`rules` の行は複数の規則を表すことがある（`s(a, i, u, e, o)`）。`edited` の行は、1 規則 1 行で書き直す */
export type LineText = {
  kind: 'blank' | 'comment' | 'heading' | 'rules';
  text: string;
  rules: RuleText[];
  edited: boolean;
};
export type RomajiFile = { path: string; lines: LineText[] };
/** キーの名前と、それが表す文字（`At` は `@`） */
export type KeyName = { name: string; glyph: string | null };

export const api = {
  start: () => invoke<Start>('start'),
  /** 学習が無効なら null */
  historyLoad: () => invoke<History | null>('history_load'),
  historyForget: (id: string) => invoke<void>('history_forget', { id }),
  historyClear: () => invoke<void>('history_clear'),
  historySetPaused: (paused: boolean) => invoke<void>('history_set_paused', { paused }),
  /** ユーザー辞書が無効なら null */
  dictionaryLoad: () => invoke<UserDictionary | null>('dictionary_load'),
  /** 語ごとの、保存できない理由（できるなら null） */
  dictionaryCheck: (words: Word[]) => invoke<(string | null)[]>('dictionary_check', { words }),
  dictionarySave: (words: Word[]) => invoke<void>('dictionary_save', { words }),
  dictionaryRegister: (word: Word) => invoke<void>('dictionary_register', { word }),
  /** 辞書に品詞表があるか。辞書の設定がなければ null */
  dictionaryHasPos: () => invoke<boolean | null>('dictionary_has_pos'),
  /** settings.lua に文字変換表（romaji）がなければ null */
  romajiLoad: () => invoke<RomajiFile | null>('romaji_load'),
  /** 保存できない理由（できるなら null） */
  romajiKeyNames: () => invoke<KeyName[]>('romaji_key_names'),
  romajiCheck: (lines: LineText[]) => invoke<string | null>('romaji_check', { lines }),
  romajiSave: (lines: LineText[]) => invoke<void>('romaji_save', { lines }),
  openSettings: (target: 'folder' | 'file') => invoke<void>('open_settings', { target }),
  openDevtools: () => invoke<void>('open_devtools'),
  quit: () => invoke<void>('quit'),
};

export function errorText(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
