// Says when fcitx5 still runs Kakiume as it was before an update: the tool's update and Pinohub restart fcitx5, but a
// .deb installed from a terminal does not, and a restart can fail. A button rather than a restart on its own, because a
// restart drops the text being typed that is not committed yet.
import { api, errorText } from './api';
import { ui } from './ui.svelte';

/** The notice of the current state (kept after the user closed it). */
let shown: number | null = null;

export async function checkImeStale(): Promise<void> {
  let stale: boolean;
  try {
    stale = await api.imeStale();
  } catch {
    return;
  }
  if (!stale) {
    dismissImeStale();
    return;
  }
  // Once while it lasts: a notice the user closed does not come back each time the window gets the focus
  if (shown !== null) return;
  shown = ui.toast('fcitx5 の再起動が必要', 'info', { label: '再起動', run: () => void restartIme() }, null);
}

export function dismissImeStale(): void {
  if (shown !== null) ui.shell.dismiss(shown);
  shown = null;
}

async function restartIme(): Promise<void> {
  try {
    if ((await api.reloadIme()) === 'done') ui.toast('fcitx5 を再起動しました');
    else ui.toast('fcitx5 を手動で再起動してください', 'error');
  } catch (e) {
    ui.toast(`IME の再起動に失敗しました: ${errorText(e)}`, 'error');
  }
  // The button closed the notice (Toasts): show it again if fcitx5 is still the old one
  shown = null;
  await checkImeStale();
}
