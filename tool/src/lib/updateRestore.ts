// The unsaved edits kept across an update (app-kit-web's core/updateRestart). They are not written to the files: the
// new version puts them back, still unsaved. App.svelte hands over what is on screen (the open page).
import type { UpdateRestart } from '@3pino/app-kit-web/core/updateRestart';
import { bindings } from './bindings.svelte';
import { conversion } from './conversion.svelte';
import { dictionary } from './dictionary.svelte';
import { modes } from './modes.svelte';
import { romaji } from './romaji.svelte';
import { symbols } from './symbols.svelte';

/** Whether an update has unsaved edits to ask about */
export const hasUnsavedEdits = (): boolean =>
  dictionary.dirty || romaji.dirty || symbols.dirty || bindings.dirty || modes.dirty || conversion.dirty;

/**
 * Takes in what is being typed in a cell that is read when it loses the focus (the romaji table's output and next
 * input). A save is asked for only right before quitting or restarting
 */
function commitTyping(): void {
  if (typeof document === 'undefined') return;
  const active = document.activeElement;
  if (active instanceof HTMLInputElement) active.blur();
}

/** Registers the unsaved edits, and returns once what an update kept is back in the stores */
export async function keepEdits(registry: UpdateRestart): Promise<void> {
  const restoring: Promise<void>[] = [];
  const keep = <T>(name: string, save: () => T | null, restore: (kept: T) => Promise<void>) =>
    registry.keep<T>(name, save, (kept) => {
      const done = restore(kept);
      restoring.push(done);
      return done;
    });
  keep('dictionary', () => dictionary.unsaved(), (kept) => dictionary.restoreEdits(kept));
  keep('romaji', () => (commitTyping(), romaji.unsaved()), (kept) => romaji.restoreEdits(kept));
  keep('symbols', () => symbols.unsaved(), (kept) => symbols.restoreEdits(kept));
  keep('bindings', () => bindings.unsaved(), (kept) => bindings.restoreEdits(kept));
  keep('modes', () => modes.unsaved(), (kept) => modes.restoreEdits(kept));
  keep('conversion', () => conversion.unsaved(), (kept) => conversion.restoreEdits(kept));
  // The restores are called before start() resolves (microtasks run in order)
  await registry.start();
  await Promise.allSettled(restoring);
}
