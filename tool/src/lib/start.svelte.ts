import { api, type Paths, type Start } from './api';

/** 起動時に Rust が教えること（開くページ・ファイルの場所・品詞の名前）。画面を出す前に 1 回読む */
let start = $state<Start | null>(null);

export async function loadStart(): Promise<Start> {
  start = await api.start();
  return start;
}

export function posLabels(): string[] {
  return start?.posLabels ?? [];
}

export function paths(): Paths | null {
  return start?.paths ?? null;
}
