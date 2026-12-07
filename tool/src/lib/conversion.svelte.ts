import { osName } from '@3pino/app-kit-web/core/platform';
import {
  api,
  errorText,
  type ConversionModelVersion,
  type ConversionOptions,
  type ConversionPageState,
  type ConversionProgress,
} from './api';

export const DEFAULT_CONVERSION_VALUES: Omit<
  ConversionOptions,
  'model' | 'modelResolved' | 'modelExists'
> = {
  backend: 'zenz',
  modelVersion: 'v3',
  inferenceLimit: 2,
  candidates: 0,
  threads: 2,
  gpuLayers: 0,
  margin: 1.0,
  liveWindow: 15,
  liveContext: 15,
  english: true,
  numbers: true,
};

const copy = (o: ConversionOptions): ConversionOptions => ({ ...o });

const snapshot = (o: ConversionOptions | null): string =>
  o
    ? JSON.stringify({
        backend: o.backend,
        model: o.model.trim(),
        modelVersion: o.modelVersion,
        inferenceLimit: o.inferenceLimit,
        candidates: o.candidates,
        threads: o.threads,
        gpuLayers: o.gpuLayers,
        margin: Math.round(o.margin * 1000) / 1000,
        liveWindow: o.liveWindow,
        liveContext: o.liveContext,
        english: o.english,
        numbers: o.numbers,
      })
    : 'null';

export function validateConversion(o: ConversionOptions | null): string | null {
  if (!o) return null;
  if (o.model.includes('\0')) return 'モデルパスに NUL 文字は使えません。';
  if (!Number.isInteger(o.threads) || o.threads < 1 || o.threads > 64) {
    return '推論スレッド数は 1〜64 の整数にしてください。';
  }
  if (!Number.isInteger(o.gpuLayers) || o.gpuLayers < 0 || o.gpuLayers > 999) {
    return 'GPU レイヤー数は 0〜999 の整数にしてください。';
  }
  if (!Number.isInteger(o.inferenceLimit) || o.inferenceLimit < 1 || o.inferenceLimit > 8) {
    return '文節拡縮の修正反復数は 1〜8 の整数にしてください。';
  }
  if (!Number.isInteger(o.candidates) || o.candidates < 0 || o.candidates > 10000) {
    return '最大候補数は 0〜10000 の整数にしてください。';
  }
  if (!Number.isFinite(o.margin) || o.margin < 0 || o.margin > 100) {
    return '辞書を書き換える確信度の差（margin）は 0〜100 にしてください。';
  }
  if (!Number.isInteger(o.liveWindow) || o.liveWindow < 0 || o.liveWindow > 400) {
    return 'ライブ変換の読み窓は 0〜400 の整数にしてください。';
  }
  if (!Number.isInteger(o.liveContext) || o.liveContext < 0 || o.liveContext > 128) {
    return 'ライブ変換の左文脈は 0〜128 の整数にしてください。';
  }
  return null;
}

class ConversionStore {
  page = $state<ConversionPageState | null>(null);
  draft = $state<ConversionOptions | null>(null);
  loaded = $state(false);
  saving = $state(false);
  installing = $state<'mozc' | 'zenz' | null>(null);
  progress = $state<ConversionProgress | null>(null);
  error = $state<string | null>(null);
  notice = $state('');

  dirty = $derived(
    this.page !== null &&
      this.draft !== null &&
      snapshot(this.draft) !== snapshot(this.page.options),
  );
  problem = $derived(validateConversion(this.draft));

  private applyState(next: ConversionPageState, preserveDraft = false): void {
    const prevModel = this.page?.options.model;
    const prevVersion = this.page?.options.modelVersion;
    const prevBackend = this.page?.options.backend;
    this.page = next;
    if (!preserveDraft || !this.draft || !this.dirty) {
      this.draft = copy(next.options);
      return;
    }
    // インストールで変わったモデル設定だけを、編集中ならそのまま反映する
    if (next.options.model !== prevModel) this.draft.model = next.options.model;
    if (next.options.modelVersion !== prevVersion) this.draft.modelVersion = next.options.modelVersion;
    if (next.options.backend !== prevBackend) this.draft.backend = next.options.backend;
    this.draft.modelResolved = next.options.modelResolved;
    this.draft.modelExists = next.options.modelExists;
  }

  private async reloadIme(done: string): Promise<string> {
    try {
      const result = await api.reloadIme();
      if (result === 'done') return `${done}（fcitx5 を再起動して反映しました）`;
      return osName() === 'windows'
        ? `${done}（入力先のアプリを再起動すると反映されます）`
        : `${done}（反映するには fcitx5 を再起動してください）`;
    } catch (e) {
      return `${done}（IME の再起動に失敗しました: ${errorText(e)}）`;
    }
  }

  async load(): Promise<void> {
    try {
      const next = await api.conversionLoad();
      this.applyState(next);
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  discard(): void {
    if (!this.page) return;
    this.draft = copy(this.page.options);
    this.error = null;
    this.notice = '';
  }

  resetDefaults(): void {
    if (!this.draft) return;
    this.draft = {
      ...this.draft,
      ...DEFAULT_CONVERSION_VALUES,
      model: '',
    };
    this.notice = '';
  }

  async save(): Promise<boolean> {
    if (!this.draft || !this.page?.editable || this.problem !== null || this.saving) {
      return false;
    }
    this.saving = true;
    this.error = null;
    try {
      const next = await api.conversionSave({
        ...this.draft,
        model: this.draft.model.trim(),
      });
      this.applyState(next);
      this.notice = await this.reloadIme('変換設定を保存しました');
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  async installMozc(): Promise<boolean> {
    if (this.installing || this.saving) return false;
    this.installing = 'mozc';
    this.progress = null;
    this.error = null;
    this.notice = '';
    try {
      const next = await api.conversionInstallMozc();
      this.applyState(next, true);
      this.notice = await this.reloadIme('最新の Mozc 辞書をインストールしました');
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.installing = null;
      this.progress = null;
    }
  }

  async installZenz(variant: ConversionModelVersion): Promise<boolean> {
    if (this.installing || this.saving) return false;
    this.installing = 'zenz';
    this.progress = null;
    this.error = null;
    this.notice = '';
    try {
      const next = await api.conversionInstallZenz(variant);
      this.applyState(next, true);
      this.notice = await this.reloadIme(`zenz (${variant}) をインストールしました`);
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.installing = null;
      this.progress = null;
    }
  }
}

export const conversion = new ConversionStore();
