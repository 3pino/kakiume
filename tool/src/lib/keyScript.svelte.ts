// keyevent.lua の誤り。ツールに編集の画面は無いので、起動時と、ウィンドウにフォーカスが戻ったとき
// （外のエディタから戻ったとき）に、IME と同じ Lua で調べる。
import { api, type KeyScript } from './api';
import { ui } from './ui.svelte';

let current = $state<KeyScript | null>(null);
/** 通知で伝えた誤り（同じ誤りは 1 回だけ伝える） */
let told: string | null = null;
let notice: number | null = null;

export function keyScript(): KeyScript | null {
  return current;
}

/** 「3 行目: …」 */
export function scriptProblem(error: NonNullable<KeyScript['error']>): string {
  if (error.kind === 'missing') return 'ファイルがありません';
  return error.line === null ? error.message : `${error.line} 行目: ${error.message}`;
}

/** 調べ直す。新しい誤りは通知する（`show` が null の画面では、誤りがすでに見えているので通知しない） */
export async function checkKeyScript(show: (() => void) | null): Promise<void> {
  const found = await api.keyeventCheck().catch(() => undefined);
  if (found === undefined) return;
  current = found;
  const error = found?.error ?? null;
  const next = error && found ? `${found.path}\n${error.line}\n${error.message}` : null;
  if (next === told) return;
  told = next;
  if (notice !== null) ui.shell.dismiss(notice);
  notice = null;
  if (!found || !error || !show) return;
  const where = error.line === null ? '' : ` の ${error.line} 行目`;
  const text = error.kind === 'missing' ? `${found.name} がありません` : `${found.name}${where}に誤りがあります`;
  notice = ui.toast(text, 'error', { label: '表示', run: show }, 15_000);
}
