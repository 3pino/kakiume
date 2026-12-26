import { beforeEach, describe, expect, it, vi } from 'vitest';

const api = vi.hoisted(() => ({ imeStale: vi.fn(), reloadIme: vi.fn() }));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));
const isFocused = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ isFocused }) }));

/** The module and the screen's state of a launch of the tool. */
let launch: typeof import('./imeStale');
let ui: typeof import('./ui.svelte').ui;

const NOTICE = 'fcitx5 の再起動が必要';
const texts = () => ui.shell.toasts.map((t) => t.text);
const notice = () => ui.shell.toasts.find((t) => t.text === NOTICE);
const settle = () => new Promise((r) => setTimeout(r, 0));
/** Presses the notice's button (which closes it, as Toasts does). */
async function press() {
  const t = notice()!;
  t.action!.run();
  ui.shell.dismiss(t.id);
  await settle();
}
/** A restart that works: the check after it finds nothing old. */
function works() {
  api.reloadIme.mockImplementation(async () => {
    api.imeStale.mockResolvedValue(null);
    return 'done';
  });
}

describe('an fcitx5 that runs Kakiume from before a change', () => {
  beforeEach(async () => {
    api.imeStale.mockReset().mockResolvedValue('libraries');
    api.reloadIme.mockReset();
    isFocused.mockReset().mockResolvedValue(true);
    vi.resetModules();
    launch = await import('./imeStale');
    ({ ui } = await import('./ui.svelte'));
  });

  it('is restarted by the tool, saying nothing', async () => {
    works();
    await Promise.all([launch.checkImeStale(), launch.checkImeStale()]);
    expect(api.reloadIme).toHaveBeenCalledTimes(1);
    expect(texts()).toEqual([]);
  });

  it('is restarted once per change, then told with a button when old again', async () => {
    works();
    await launch.checkImeStale();
    api.imeStale.mockResolvedValue('libraries');
    await launch.checkImeStale();
    expect(api.reloadIme).toHaveBeenCalledTimes(1);
    expect(texts()).toEqual([NOTICE]);
    expect(notice()!.action!.label).toBe('再起動');
  });

  it('is left alone until the window has the focus', async () => {
    works();
    isFocused.mockResolvedValue(false);
    await launch.checkImeStale();
    expect(api.reloadIme).not.toHaveBeenCalled();
    expect(texts()).toEqual([]);
    isFocused.mockResolvedValue(true);
    await launch.checkImeStale();
    expect(api.reloadIme).toHaveBeenCalledTimes(1);
    expect(texts()).toEqual([]);
  });

  it('is restarted again for another change, saying nothing', async () => {
    works();
    for (const change of ['settings 100s', 'settings 200s']) {
      api.imeStale.mockResolvedValue(change);
      await launch.checkImeStale();
    }
    expect(api.reloadIme).toHaveBeenCalledTimes(2);
    expect(texts()).toEqual([]);
  });

  it('shows the notice when the restart cannot be done, and keeps it closed once closed', async () => {
    api.reloadIme.mockResolvedValue('manual');
    await launch.checkImeStale();
    expect(texts()).toEqual([NOTICE]);
    ui.shell.dismiss(notice()!.id);
    await launch.checkImeStale();
    expect(texts()).toEqual([]);
    expect(api.reloadIme).toHaveBeenCalledTimes(1);
  });

  it('says why the restart failed', async () => {
    api.reloadIme.mockRejectedValue('fcitx5 が起動しません');
    await launch.checkImeStale();
    expect(texts()).toEqual(['fcitx5 の再起動に失敗しました: fcitx5 が起動しません', NOTICE]);
  });

  it('goes away once fixed, and stays as it is when it cannot be checked', async () => {
    api.reloadIme.mockResolvedValue('manual');
    await launch.checkImeStale();
    api.imeStale.mockRejectedValue(new Error('x'));
    await launch.checkImeStale();
    expect(texts()).toEqual([NOTICE]);
    api.imeStale.mockResolvedValue(null);
    await launch.checkImeStale();
    expect(texts()).toEqual([]);
  });

  it('restarts with the button', async () => {
    api.reloadIme.mockResolvedValueOnce('manual');
    await launch.checkImeStale();
    works();
    await press();
    expect(texts()).toEqual(['fcitx5 を再起動しました']);
  });

  it('keeps the notice when the button cannot restart either', async () => {
    api.reloadIme.mockResolvedValue('manual');
    await launch.checkImeStale();
    await press();
    expect(texts()).toEqual(['fcitx5 を手動で再起動してください', NOTICE]);
  });
});
