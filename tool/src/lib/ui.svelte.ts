import { Shell } from '@3pino/app-kit-web/shell';

/** 画面の状態: トースト・確認（土台の Shell）。 */
class Ui {
  readonly shell = new Shell();

  toast(text: string, kind: 'info' | 'error' = 'info', action?: { label: string; run: () => void }, ms: number | null = 5000) {
    return this.shell.toast(text, kind, action, ms);
  }

  confirm = (opts: Parameters<Shell['confirm']>[0]) => this.shell.confirm(opts);
}

export const ui = new Ui();
