// Rust 側（src-tauri/src/commands.rs）の呼び出し。ファイルを読み書きするのは Rust だけ。
import { invoke } from '@tauri-apps/api/core';

export type Page = 'history' | 'dictionary' | 'settings';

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
  openSettings: (target: 'folder' | 'file') => invoke<void>('open_settings', { target }),
  quit: () => invoke<void>('quit'),
};

export function errorText(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
