import { beforeEach, describe, expect, it, vi } from 'vitest';

const api = vi.hoisted(() => ({ imeStale: vi.fn(), reloadIme: vi.fn() }));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { checkImeStale, dismissImeStale } from './imeStale';
import { ui } from './ui.svelte';

const NOTICE = 'fcitx5 の再起動が必要';
const texts = () => ui.shell.toasts.map((t) => t.text);
const notice = () => ui.shell.toasts.find((t) => t.text === NOTICE);
/** Presses the notice's button (which closes it, as Toasts does). */
async function press() {
  const t = notice()!;
  t.action!.run();
  ui.shell.dismiss(t.id);
  await new Promise((r) => setTimeout(r, 0));
}

describe('the notice of an fcitx5 that runs Kakiume from before an update', () => {
  beforeEach(() => {
    dismissImeStale();
    ui.shell.toasts = [];
    api.imeStale.mockReset().mockResolvedValue(true);
    api.reloadIme.mockReset();
  });

  it('shows once, with a button, and does not come back after the user closed it', async () => {
    await Promise.all([checkImeStale(), checkImeStale()]);
    expect(texts()).toEqual([NOTICE]);
    expect(notice()!.action!.label).toBe('再起動');
    ui.shell.dismiss(notice()!.id);
    await checkImeStale();
    expect(texts()).toEqual([]);
  });

  it('goes away once fixed, comes back when old again, and stays as it is when it cannot be checked', async () => {
    await checkImeStale();
    api.imeStale.mockRejectedValue(new Error('x'));
    await checkImeStale();
    expect(texts()).toEqual([NOTICE]);
    api.imeStale.mockResolvedValue(false);
    await checkImeStale();
    expect(texts()).toEqual([]);
    api.imeStale.mockResolvedValue(true);
    await checkImeStale();
    expect(texts()).toEqual([NOTICE]);
  });

  it('restarts with the button', async () => {
    await checkImeStale();
    api.reloadIme.mockImplementation(async () => {
      api.imeStale.mockResolvedValue(false);
      return 'done';
    });
    await press();
    expect(api.reloadIme).toHaveBeenCalledTimes(1);
    expect(texts()).toEqual(['fcitx5 を再起動しました']);
  });

  it('says when it could not restart, and keeps the notice', async () => {
    await checkImeStale();
    api.reloadIme.mockResolvedValue('manual');
    await press();
    expect(texts()).toEqual(['fcitx5 を手動で再起動してください', NOTICE]);
  });
});
