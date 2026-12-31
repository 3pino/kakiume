/**
 * 初期設定の状態。初めての起動（`first`）では、辞書とモデルのダウンロードと、入力方式への追加を、開いた時点で始める。
 * 「設定」からもう一度開いたとき（`again`）は、ボタンを押すまで何も変えない。
 */
import { listen } from '@tauri-apps/api/event';
import { api, errorText, type ConversionProgress, type Ime, type Layout, type OnboardingState } from './api';
import { loadStart } from './start.svelte';

export type Download = 'mozc' | 'zenz';
export const DOWNLOADS: readonly { task: Download; name: string }[] = [
  { task: 'mozc', name: 'Mozc 辞書' },
  { task: 'zenz', name: 'zenz モデル' },
];

export const defaultToggle = (windows: boolean): string => (windows ? 'Alt>Backquote' : 'Shift>Space');

/** ダウンロードの失敗の理由。通信の部品の英語の文は、利用者の言葉にする */
export function reason(error: unknown): string {
  const text = errorText(error);
  return /error sending request|error decoding|通信が途切れました/.test(text) ? '通信できません' : text;
}

class Onboarding {
  mode = $state<'first' | 'again' | null>(null);
  info = $state<OnboardingState | null>(null);
  ime = $state<Ime | null>(null);
  /** 開いたときに Fcitx 5 が無効だった: その手順を出す */
  fcitxStep = $state(false);
  /** 開いたときのキーボードが英語。途中で変えない（手順の数が変わらないように） */
  englishKeyboard = $state(false);
  /** この画面で配列を選んだ */
  chosen = $state(false);
  adding = $state(false);
  addError = $state<string | null>(null);
  enabling = $state(false);
  enableError = $state<string | null>(null);
  downloading = $state<Download | null>(null);
  progress = $state<ConversionProgress | null>(null);
  errors = $state<Partial<Record<Download, string>>>({});
  private queue: Download[] = [];
  private running = false;
  private listening = false;

  /** ツールの起動時。初めての起動なら開く */
  async start(): Promise<void> {
    if ((await api.onboardingState()).first) await this.open('first');
  }

  async open(mode: 'first' | 'again'): Promise<void> {
    const info = await api.onboardingState();
    const ime = await api.imeState();
    this.info = info;
    this.ime = ime;
    this.fcitxStep = ime.fcitxDisabled;
    this.englishKeyboard = info.englishKeyboard;
    this.chosen = false;
    this.addError = null;
    this.enableError = null;
    // 初めての起動が終わっていなければ、「設定」から開いてもその続き
    this.mode = info.first ? 'first' : mode;
    if (this.mode === 'first') {
      void this.download();
      if (!ime.fcitxDisabled) void this.addIme();
    }
  }

  /** 足りないものを、1 つずつ */
  async download(only?: Download): Promise<void> {
    for (const { task } of DOWNLOADS) {
      if (only && task !== only) continue;
      if (this.installed(task) || this.queue.includes(task) || this.downloading === task) continue;
      delete this.errors[task];
      this.queue.push(task);
    }
    if (this.running) return;
    this.running = true;
    try {
      await this.listen();
      for (let task = this.queue.shift(); task; task = this.queue.shift()) {
        this.progress = null;
        this.downloading = task;
        try {
          if (task === 'mozc') await api.conversionInstallMozc();
          else await api.conversionInstallZenz('v3.2');
          this.info = await api.onboardingState();
        } catch (e) {
          this.errors[task] = reason(e);
        } finally {
          this.downloading = null;
        }
      }
    } finally {
      this.running = false;
    }
  }

  installed(task: Download): boolean {
    return !!(task === 'mozc' ? this.info?.dictionary : this.info?.model);
  }

  private async listen(): Promise<void> {
    if (this.listening) return;
    this.listening = true;
    await listen<ConversionProgress>('kakiume://conversion-progress', (event) => {
      this.progress = event.payload;
    });
  }

  async chooseLayout(layout: Layout): Promise<void> {
    if (this.mode !== 'first') return;
    this.info = await api.onboardingLayout(layout);
    this.chosen = true;
  }

  async chooseToggle(key: string): Promise<void> {
    if (this.mode !== 'first') return;
    this.info = await api.onboardingToggle(key);
  }

  async addIme(): Promise<void> {
    if (this.adding) return;
    this.adding = true;
    this.addError = null;
    try {
      this.ime = await api.imeAdd();
      if (!this.ime.added) this.addError = '追加できません';
    } catch (e) {
      this.addError = errorText(e);
    } finally {
      this.adding = false;
    }
  }

  async enableFcitx(): Promise<void> {
    if (this.enabling) return;
    this.enabling = true;
    this.enableError = null;
    try {
      this.ime = await api.imeEnableFcitx();
      if (this.mode === 'first') void this.addIme();
    } catch (e) {
      this.enableError = errorText(e);
    } finally {
      this.enabling = false;
    }
  }

  /** 手で設定した分を読み直す */
  async refreshIme(): Promise<void> {
    if (this.adding || this.enabling) return;
    const ime = await api.imeState().catch(() => null);
    if (ime && !this.adding && !this.enabling) {
      this.ime = ime;
      if (ime.added) this.addError = null;
    }
  }

  async finish(): Promise<void> {
    if (this.mode === 'first') await api.onboardingFinish();
    this.mode = null;
    await loadStart();
  }
}

export const onboarding = new Onboarding();
