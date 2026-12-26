// An fcitx5 that still runs Kakiume as it was before a change (a .deb installed from a terminal, a restart that failed,
// settings.jsonc edited) is restarted by the tool itself, once for each change; only when that does not do it is there a
// notice with a button. By itself it does so only while the tool's window has the focus, so that no other application
// has text being typed that the restart would drop.
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, errorText } from './api';
import { ui } from './ui.svelte';

/** The change the tool last restarted fcitx5 for by itself */
let restartedFor: string | null = null;
/** A check runs: one at a time, so that a second one does not show the notice while the restart runs. */
let checking = false;
/** The notice of the current state (kept after the user closed it). */
let shown: number | null = null;

export async function checkImeStale(): Promise<void> {
  if (checking) return;
  checking = true;
  try {
    const stale = await api.imeStale().catch(() => undefined);
    if (stale === undefined) return;
    if (stale === null) {
      dismissImeStale();
      return;
    }
    if (stale !== restartedFor) {
      // Without the focus: left for the next time the window gets it
      if (!(await getCurrentWindow().isFocused().catch(() => false))) return;
      restartedFor = stale;
      if ((await restartIme()) === 'done') return;
    }
    // Once while it lasts: a notice the user closed does not come back each time the window gets the focus
    shown ??= ui.toast('fcitx5 の再起動が必要', 'info', { label: '再起動', run: () => void restartFromNotice() }, null);
  } finally {
    checking = false;
  }
}

export function dismissImeStale(): void {
  if (shown !== null) ui.shell.dismiss(shown);
  shown = null;
}

async function restartIme(): Promise<'done' | 'manual' | 'failed'> {
  try {
    return await api.reloadIme();
  } catch (e) {
    ui.toast(`fcitx5 の再起動に失敗しました: ${errorText(e)}`, 'error');
    return 'failed';
  }
}

async function restartFromNotice(): Promise<void> {
  const result = await restartIme();
  if (result === 'done') ui.toast('fcitx5 を再起動しました');
  if (result === 'manual') ui.toast('fcitx5 を手動で再起動してください', 'error');
  // The button closed the notice (Toasts): show it again if fcitx5 is still the old one
  shown = null;
  await checkImeStale();
}
