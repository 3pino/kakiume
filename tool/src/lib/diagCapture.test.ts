// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import type { DiagLogEntry } from '@3pino/app-kit-web/diag';
import { startDiagCapture } from './diagCapture';

describe('画面の診断ログ', () => {
  it('console とエラーの本文を書かない', () => {
    const written: DiagLogEntry[] = [];
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const stop = startDiagCapture({
      writeBatch: async (entries) => {
        written.push(...entries);
      },
    });

    console.error('秘密の文章', new Error('秘密の単語'));
    window.dispatchEvent(new ErrorEvent('error', { message: '秘密の候補', error: new Error('秘密の候補'), lineno: 7 }));
    const rejection = new Event('unhandledrejection') as Event & { reason: unknown };
    rejection.reason = '秘密の辞書';
    window.dispatchEvent(rejection);
    stop();

    const text = written.map((entry) => entry.message).join('\n');
    expect(text).toContain('script-error line=7');
    expect(text).toContain('unhandled-rejection');
    expect(text).not.toContain('秘密');
    vi.restoreAllMocks();
  });
});
