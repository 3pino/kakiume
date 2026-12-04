import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.1.0' }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

import { githubUpdateBackend } from './updater.svelte';

function release(tag: string | null, status = 200) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response(tag ? JSON.stringify({ tag_name: tag, body: 'notes' }) : '{}', { status })),
  );
}

describe('GitHub の Releases での版の確認', () => {
  afterEach(() => vi.unstubAllGlobals());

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
