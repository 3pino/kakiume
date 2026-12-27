// 「保存して閉じる」: saves every unsaved edit before the window closes
import type { Page } from './api';
import { bindings } from './bindings.svelte';
import { conversion } from './conversion.svelte';
import { dictionary } from './dictionary.svelte';
import { modes } from './modes.svelte';
import { romaji } from './romaji.svelte';
import { symbols } from './symbols.svelte';

/**
 * `'saved'` when the window may close and `'failed'` when a save failed. A table whose file changed outside is not
 * written over: its page is returned, which asks before doing that. `shown` is the page on screen
 */
export async function saveForClose(shown: Page): Promise<'saved' | 'failed' | Page> {
  const changed: Page[] = [];
  for (const [page, table] of [['romaji', romaji], ['symbols', symbols], ['bindings', bindings], ['modes', modes]] as const) {
    if (!table.dirty || !(await table.changedOutside())) continue;
    changed.push(page);
    table.external = true;
    if (page !== shown) table.keepOnOpen();
  }
  const save = async (table: { dirty: boolean; save(): Promise<boolean> }, page?: Page) =>
    !table.dirty || (page !== undefined && changed.includes(page)) || (await table.save());
  const saved =
    (await save(dictionary)) &&
    (await save(romaji, 'romaji')) &&
    (await save(symbols, 'symbols')) &&
    (await save(bindings, 'bindings')) &&
    (await save(modes, 'modes')) &&
    (await save(conversion));
  if (!saved) return 'failed';
  return changed[0] ?? 'saved';
}
