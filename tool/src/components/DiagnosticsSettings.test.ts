// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import DiagnosticsSettings from './DiagnosticsSettings.svelte';

const h = vi.hoisted(() => ({
  build: vi.fn(async () => 'diagnostic report'),
  exportLog: vi.fn(async () => ({ path: '/tmp/kakiume-log.txt', name: 'kakiume-log.txt' })),
  openExport: vi.fn(async (_path: string) => {}),
  clear: vi.fn(async () => {}),
  copy: vi.fn(async (_text: string) => true),
  confirm: vi.fn(async (_opts: unknown) => true),
  toast: vi.fn((_text: string, _kind?: string, _action?: unknown) => {}),
}));

vi.mock('../lib/api', () => ({
  api: {
    diagBuildReport: h.build,
    diagExport: h.exportLog,
    diagOpenExport: h.openExport,
    diagClear: h.clear,
  },
  errorText: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));
vi.mock('@3pino/app-kit-web/core/clipboard', () => ({ copyText: h.copy }));
vi.mock('../lib/ui.svelte', () => ({ ui: { confirm: h.confirm, toast: h.toast } }));

let instance: ReturnType<typeof mount> | undefined;

beforeEach(() => {
  vi.clearAllMocks();
  h.copy.mockResolvedValue(true);
  h.confirm.mockResolvedValue(true);
});

afterEach(async () => {
  if (instance) await unmount(instance);
  instance = undefined;
  document.body.innerHTML = '';
});

function render() {
  instance = mount(DiagnosticsSettings, { target: document.body });
  flushSync();
}

function button(selector: string) {
  return document.querySelector<HTMLButtonElement>(selector)!;
}

describe('診断ログの設定行', () => {
  it('「ログ」行で保存・コピー・消去ボタンを表示し、説明文を出さない', () => {
    render();
    expect(document.querySelector('.setting-row-name')?.textContent).toBe('ログ');
    expect(document.querySelector('.setting-row-description')).toBeNull();
    expect(button('.diagnostics-send').textContent?.trim()).toBe('保存');
    expect(button('.diagnostics-copy').textContent?.trim()).toBe('コピー');
    const clear = button('.diagnostics-clear');
    expect(clear.getAttribute('aria-label')).toBe('ログを消去');
    expect(clear.textContent?.trim()).toBe('');
    expect(clear.querySelector('svg')).not.toBeNull();
  });

  it('保存中は操作を無効にし、完了後に保存フォルダを開いて通知を出す', async () => {
    let finish!: (value: { path: string; name: string }) => void;
    h.exportLog.mockImplementationOnce(
      () => new Promise<{ path: string; name: string }>((resolve) => {
        finish = resolve;
      }),
    );
    render();
    button('.diagnostics-send').click();
    await vi.waitFor(() => expect(h.exportLog).toHaveBeenCalledTimes(1));
    flushSync();
    expect([...document.querySelectorAll('button')].every((b) => b.disabled)).toBe(true);
    finish({ path: '/tmp/kakiume-log-1.txt', name: 'kakiume-log-1.txt' });
    await vi.waitFor(() => expect(h.openExport).toHaveBeenCalledWith('/tmp/kakiume-log-1.txt'));
    await vi.waitFor(() => expect(h.toast).toHaveBeenCalledTimes(1));
    expect(h.toast).toHaveBeenCalledWith(
      'kakiume-log-1.txt を保存しました',
      'info',
      expect.objectContaining({ label: '開く' }),
    );
    flushSync();
    expect([...document.querySelectorAll('button')].every((b) => !b.disabled)).toBe(true);
  });

  it('レポートをコピーできる', async () => {
    render();
    button('.diagnostics-copy').click();
    await vi.waitFor(() => expect(h.copy).toHaveBeenCalledWith('diagnostic report'));
    expect(h.toast).toHaveBeenCalledWith('ログをコピーしました', 'info');
  });

  it('ゴミ箱は確認が承認されたときだけ消去する', async () => {
    h.confirm.mockResolvedValueOnce(false);
    render();
    button('.diagnostics-clear').click();
    await vi.waitFor(() => expect(h.confirm).toHaveBeenCalledTimes(1));
    expect(h.clear).not.toHaveBeenCalled();
    button('.diagnostics-clear').click();
    await vi.waitFor(() => expect(h.clear).toHaveBeenCalledTimes(1));
  });
});
