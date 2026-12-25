// 画面の記録（診断ログ）。画面はユーザー辞書や学習履歴の文字を持つので、console もエラーの本文も書かない（行番号と種類のみ）。
import { installDiagCapture, type DiagCaptureOptions } from '@3pino/app-kit-web/diag';

export const startDiagCapture = (options: Pick<DiagCaptureOptions, 'writeBatch' | 'flushMs'> = {}) =>
  installDiagCapture({ ...options, mode: 'allowlist' });
