import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.1.0' }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
const os = vi.hoisted(() => ({ name: 'linux' }));
vi.mock('@3pino/app-kit-web/core/platform', async (original) => ({ ...(await original<object>()), osName: () => os.name }));
const api = vi.hoisted(() => ({ reloadIme: vi.fn(async () => 'done') }));
vi.mock('./api', () => ({ api }));

import { githubUpdateBackend, RELEASES_URL, REPO, tauriUpdateBackend } from './updater.svelte';

function release(tag: string | null, status = 200) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response(tag ? JSON.stringify({ tag_name: tag, body: 'notes' }) : '{}', { status })),
  );
}

describe('GitHub の Releases での版の確認', () => {
  afterEach(() => vi.unstubAllGlobals());

  // opener:allow-open-url は、開ていい URL の範囲（scope）を付けないとどの URL も断られる（「アップデート」が効かなかった原因）
  it('リリースのページを開く権限が、その URL を含む範囲で与えられている', () => {
    const caps = JSON.parse(readFileSync('src-tauri/capabilities/default.json', 'utf8'));
    const open = caps.permissions.find((p: unknown) => typeof p === 'object' && (p as { identifier: string }).identifier === 'opener:allow-open-url');
    expect(open, 'opener:allow-open-url に allow の範囲が必要').toBeTruthy();
    const patterns: string[] = open.allow.map((a: { url: string }) => a.url);
    const prefix = patterns.map((p) => p.replace(/\*+$/, '')).find((p) => RELEASES_URL.startsWith(p));
    expect(prefix).toBeTruthy();
  });

  it('has the updater look at latest.json of this repository, with the public key and the permissions', () => {
    const conf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
    expect(conf.plugins.updater.endpoints).toEqual([`https://github.com/${REPO}/releases/latest/download/latest.json`]);
    expect(conf.plugins.updater.pubkey).toMatch(/^[A-Za-z0-9+/=]{100,}$/);
    const caps = JSON.parse(readFileSync('src-tauri/capabilities/default.json', 'utf8'));
    expect(caps.permissions).toContain('updater:default');
    expect(caps.permissions).toContain('process:allow-restart');
    // Without it there is no error: the update installs and nothing is saved
    expect(caps.permissions).toContain('update-restart:default');
  });

  it('restarts fcitx5 after an install on Linux, before the tool restarts (not on Windows)', async () => {
    os.name = 'linux';
    const linux = tauriUpdateBackend();
    expect(linux.restartPlugin).toBeTruthy();
    await linux.afterInstall!();
    expect(api.reloadIme).toHaveBeenCalledTimes(1);
    os.name = 'windows';
    expect(tauriUpdateBackend().afterInstall).toBeUndefined();
  });

  it('新しい版があれば、その版を返す', async () => {
    release('v0.2.0');
    const update = await githubUpdateBackend().checkDesktop();
    expect(update?.version).toBe('0.2.0');
    expect(update?.body).toBe('notes');
  });

  it('同じ版・古い版・リリースがまだ無いときは null', async () => {
    release('v0.1.0');
    expect(await githubUpdateBackend().checkDesktop()).toBeNull();
    release('v0.0.9');
    expect(await githubUpdateBackend().checkDesktop()).toBeNull();
    release(null, 404);
    expect(await githubUpdateBackend().checkDesktop()).toBeNull();
  });

  it('問い合わせの上限・通信の失敗は、メッセージつきの例外', async () => {
    release(null, 403);
    await expect(githubUpdateBackend().checkDesktop()).rejects.toThrow('上限');
    release(null, 500);
    await expect(githubUpdateBackend().checkDesktop()).rejects.toThrow('HTTP 500');
  });
});
