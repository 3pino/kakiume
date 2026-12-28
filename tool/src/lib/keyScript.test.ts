import { beforeEach, describe, expect, it, vi } from 'vitest';

const api = vi.hoisted(() => ({ keyeventCheck: vi.fn() }));
vi.mock('./api', () => ({ api }));

let module: typeof import('./keyScript.svelte');
let ui: typeof import('./ui.svelte').ui;

const texts = () => ui.shell.toasts.map((t) => t.text);
const script = (error: object | null) => ({ name: 'keyevent.lua', path: '/k/keyevent.lua', error });
const broken = { kind: 'syntax', line: 3, source: 'if a', message: "'then' expected" };

describe('keyevent.lua の誤り', () => {
  beforeEach(async () => {
    api.keyeventCheck.mockReset();
    vi.resetModules();
    module = await import('./keyScript.svelte');
    ({ ui } = await import('./ui.svelte'));
  });

  it('同じ誤りは 1 回だけ通知し、直ったら通知を消す', async () => {
    api.keyeventCheck.mockResolvedValue(script(broken));
    await module.checkKeyScript(() => {});
    await module.checkKeyScript(() => {});
    expect(texts()).toEqual(['keyevent.lua の 3 行目に誤りがあります']);
    expect(module.scriptProblem(module.keyScript()!.error!)).toBe("3 行目: 'then' expected");
    api.keyeventCheck.mockResolvedValue(script(null));
    await module.checkKeyScript(() => {});
    expect(texts()).toEqual([]);
    expect(module.keyScript()!.error).toBeNull();
  });

  it('誤りが見えている画面では通知しない', async () => {
    api.keyeventCheck.mockResolvedValue(script({ ...broken, kind: 'missing', line: null }));
    await module.checkKeyScript(null);
    expect(texts()).toEqual([]);
    expect(module.scriptProblem(module.keyScript()!.error!)).toBe('ファイルがありません');
  });
});
