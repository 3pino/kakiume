import {
  api,
  errorText,
  type ConversionModelVersion,
  type ConversionOptions,
  type ConversionPageState,
  type ConversionProgress,
  type CustomTsvInput,
  type ExtraDictionary,
} from './api';
import { reloadImeNotice } from './reloadIme';

export type PendingExtraAction = 'install' | 'remove';

export type PendingCustomAdd = {
  name: string;
  entries: number;
  path?: string;
  content?: string;
};

/** The unsaved edits kept across an update. A new version reads what an older one saved: keep it readable */
export type ConversionEdits = {
  /** Only the settings that were changed; null when none was */
  options: Partial<ConversionOptions> | null;
  extraActions: Record<string, PendingExtraAction>;
  enabled: Record<string, boolean>;
  customAdds: Record<string, PendingCustomAdd>;
  customRemovals: Record<string, true>;
};

export const DEFAULT_CONVERSION_VALUES: Omit<
  ConversionOptions,
  'model' | 'modelResolved' | 'modelExists'
> = {
  backend: 'zenz',
  modelVersion: 'v3.2',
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

/** The settings as they are compared, to tell whether one was changed */
const compared = (o: ConversionOptions) => ({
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
});

const snapshot = (o: ConversionOptions | null): string => JSON.stringify(o && compared(o));

/** The settings of `draft` that differ from `from` */
function changedOptions(draft: ConversionOptions, from: ConversionOptions): Partial<ConversionOptions> {
  const before = compared(from);
  const after = compared(draft);
  const names = Object.keys(after) as (keyof typeof after)[];
  return Object.fromEntries(names.filter((name) => after[name] !== before[name]).map((name) => [name, draft[name]]));
}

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

export function progressPercent(p: ConversionProgress): number | null {
  if (!p.total || p.total <= 0) return null;
  return Math.min(100, Math.round((p.current / p.total) * 100));
}

export function formatProgress(p: ConversionProgress): string {
  if (p.task === 'zenz' && p.total && p.total > 1024 * 1024) {
    const doneMb = (p.current / (1024 * 1024)).toFixed(1);
    const totalMb = (p.total / (1024 * 1024)).toFixed(1);
    const pct = progressPercent(p);
    return `${p.message} ${pct ?? 0}% (${doneMb} / ${totalMb} MB)`;
  }
  return p.message;
}

class ConversionStore {
  page = $state<ConversionPageState | null>(null);
  draft = $state<ConversionOptions | null>(null);
  pendingExtraActions = $state<Record<string, PendingExtraAction>>({});
  pendingEnabled = $state<Record<string, boolean>>({});
  pendingCustomAdds = $state<Record<string, PendingCustomAdd>>({});
  pendingCustomRemovals = $state<Record<string, true>>({});
  loaded = $state(false);
  saving = $state(false);
  installing = $state<string | null>(null);
  progress = $state<ConversionProgress | null>(null);
  error = $state<string | null>(null);
  notice = $state('');

  optionsDirty = $derived(
    this.page !== null &&
      this.draft !== null &&
      snapshot(this.draft) !== snapshot(this.page.options),
  );
  extraPendingCount = $derived(
    Object.keys(this.pendingExtraActions).length +
      Object.keys(this.pendingEnabled).filter((k) => k.startsWith('dictionaries/')).length,
  );
  customPendingCount = $derived(
    Object.keys(this.pendingCustomAdds).length +
      Object.keys(this.pendingCustomRemovals).length +
      Object.keys(this.pendingEnabled).filter((k) => k.startsWith('custom-dictionaries/')).length,
  );
  dirty = $derived(
    this.optionsDirty || this.extraPendingCount > 0 || this.customPendingCount > 0,
  );
  problem = $derived(validateConversion(this.draft));

  private clearPending(): void {
    this.pendingExtraActions = {};
    this.pendingEnabled = {};
    this.pendingCustomAdds = {};
    this.pendingCustomRemovals = {};
  }

  private applyState(next: ConversionPageState, preserveDraft = false): void {
    const prevModel = this.page?.options.model;
    const prevVersion = this.page?.options.modelVersion;
    const prevBackend = this.page?.options.backend;
    const hadOptionsDirty = this.optionsDirty;
    this.page = next;
    if (!preserveDraft) {
      this.clearPending();
    }
    if (!preserveDraft || !this.draft || !hadOptionsDirty) {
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

  unsaved(): ConversionEdits | null {
    if (!this.dirty) return null;
    return {
      options: this.optionsDirty ? changedOptions(this.draft!, this.page!.options) : null,
      extraActions: $state.snapshot(this.pendingExtraActions),
      enabled: $state.snapshot(this.pendingEnabled),
      customAdds: $state.snapshot(this.pendingCustomAdds),
      customRemovals: $state.snapshot(this.pendingCustomRemovals),
    };
  }

  /** After an update: reads the state as it is now and puts the kept edits back, still unsaved. Throws when it cannot
   * be read: the edits are then not on screen, and only the next update keeps them again */
  async restoreEdits(edits: ConversionEdits): Promise<void> {
    await this.load(true);
    if (!this.page) throw new Error(this.error ?? 'conversion page not loaded');
    // Settings that were not changed stay as they are now
    if (edits.options) this.draft = { ...copy(this.page.options), ...edits.options };
    this.pendingExtraActions = edits.extraActions;
    this.pendingEnabled = edits.enabled;
    this.pendingCustomAdds = edits.customAdds;
    this.pendingCustomRemovals = edits.customRemovals;
  }

  async load(preserveDraft = false): Promise<void> {
    try {
      const next = await api.conversionLoad();
      this.applyState(next, preserveDraft);
      this.error = null;
      this.notice = '';
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  discard(): void {
    if (!this.page) return;
    this.draft = copy(this.page.options);
    this.clearPending();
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

  pendingExtraAction(id: string): PendingExtraAction | null {
    return this.pendingExtraActions[id] ?? null;
  }

  effectiveExtraInstalled(dict: ExtraDictionary): boolean {
    const action = this.pendingExtraAction(dict.id);
    if (action === 'install') return true;
    if (action === 'remove') return false;
    return dict.installed;
  }

  effectiveEnabled(relativePath: string, serverEnabled: boolean, baseline = serverEnabled): boolean {
    return relativePath in this.pendingEnabled ? this.pendingEnabled[relativePath] : baseline;
  }

  stageExtraAction(dict: ExtraDictionary, action: PendingExtraAction | null): void {
    this.error = null;
    this.notice = '';
    const nextActions = { ...this.pendingExtraActions };
    const nextEnabled = { ...this.pendingEnabled };
    if (action === null) {
      delete nextActions[dict.id];
      if (!dict.installed) {
        delete nextEnabled[dict.relativePath];
      }
    } else if (action === 'remove' && !dict.installed) {
      delete nextActions[dict.id];
      delete nextEnabled[dict.relativePath];
    } else {
      nextActions[dict.id] = action;
      if (action === 'remove') {
        delete nextEnabled[dict.relativePath];
      }
    }
    this.pendingExtraActions = nextActions;
    this.pendingEnabled = nextEnabled;
  }

  stageDictionaryEnabled(relativePath: string, baselineEnabled: boolean, enabled: boolean): void {
    this.error = null;
    this.notice = '';
    const nextEnabled = { ...this.pendingEnabled };
    if (enabled === baselineEnabled) {
      delete nextEnabled[relativePath];
    } else {
      nextEnabled[relativePath] = enabled;
    }
    this.pendingEnabled = nextEnabled;
  }

  async stageCustomFiles(inputs: CustomTsvInput[]): Promise<number> {
    if (this.saving || this.installing) return 0;
    this.error = null;
    this.notice = '';
    let added = 0;
    const nextAdds = { ...this.pendingCustomAdds };
    const nextRemovals = { ...this.pendingCustomRemovals };
    const errors: string[] = [];
    for (const input of inputs) {
      try {
        const info = await api.conversionValidateCustomTsv(input);
        delete nextRemovals[info.name];
        nextAdds[info.name] = {
          name: info.name,
          entries: info.entries,
          path: input.path,
          content: input.content,
        };
        added += 1;
      } catch (e) {
        errors.push(errorText(e));
      }
    }
    this.pendingCustomAdds = nextAdds;
    this.pendingCustomRemovals = nextRemovals;
    if (errors.length > 0) {
      this.error = errors.join(' / ');
    }
    return added;
  }

  stageCustomRemove(name: string, existsOnDisk: boolean): void {
    this.error = null;
    this.notice = '';
    const rel = `custom-dictionaries/${name}`;
    const nextAdds = { ...this.pendingCustomAdds };
    const nextRemovals = { ...this.pendingCustomRemovals };
    const nextEnabled = { ...this.pendingEnabled };
    if (name in nextAdds) {
      delete nextAdds[name];
      if (!existsOnDisk) {
        delete nextEnabled[rel];
      }
    } else if (existsOnDisk) {
      nextRemovals[name] = true;
      delete nextEnabled[rel];
    }
    this.pendingCustomAdds = nextAdds;
    this.pendingCustomRemovals = nextRemovals;
    this.pendingEnabled = nextEnabled;
  }

  undoCustomRemove(name: string): void {
    this.error = null;
    this.notice = '';
    const nextRemovals = { ...this.pendingCustomRemovals };
    delete nextRemovals[name];
    this.pendingCustomRemovals = nextRemovals;
  }

  async save(): Promise<boolean> {
    if (
      !this.draft ||
      !this.page?.editable ||
      !this.dirty ||
      this.problem !== null ||
      this.saving ||
      this.installing
    ) {
      return false;
    }
    this.saving = true;
    this.error = null;
    this.notice = '';
    let latest: ConversionPageState | null = null;
    try {
      if (this.optionsDirty) {
        latest = await api.conversionSave({
          ...this.draft,
          model: this.draft.model.trim(),
        });
        this.applyState(latest, true);
        this.draft = copy(latest.options);
      }

      const installIds = Object.entries(this.pendingExtraActions)
        .filter(([, action]) => action === 'install')
        .map(([id]) => id);
      for (const id of installIds) {
        this.installing = id;
        this.progress = null;
        latest = await api.conversionInstallExtraDictionary(id);
        const nextActions = { ...this.pendingExtraActions };
        delete nextActions[id];
        this.pendingExtraActions = nextActions;
        this.applyState(latest, true);
      }
      this.installing = null;
      this.progress = null;

      const removeIds = Object.entries(this.pendingExtraActions)
        .filter(([, action]) => action === 'remove')
        .map(([id]) => id);
      for (const id of removeIds) {
        latest = await api.conversionRemoveExtraDictionary(id);
        const nextActions = { ...this.pendingExtraActions };
        delete nextActions[id];
        this.pendingExtraActions = nextActions;
        this.applyState(latest, true);
      }

      const customAdds = Object.values(this.pendingCustomAdds).map(
        ({ name, path, content }) => ({ name, path, content }),
      );
      const customRemovals = Object.keys(this.pendingCustomRemovals);
      if (customAdds.length > 0 || customRemovals.length > 0) {
        latest = await api.conversionSaveCustomDictionaries(customAdds, customRemovals);
        this.pendingCustomAdds = {};
        this.pendingCustomRemovals = {};
        this.applyState(latest, true);
      }

      const enabledEntries = Object.entries(this.pendingEnabled);
      for (const [target, enabled] of enabledEntries) {
        latest = await api.conversionSetDictionaryEnabled(target, enabled);
        const nextEnabled = { ...this.pendingEnabled };
        delete nextEnabled[target];
        this.pendingEnabled = nextEnabled;
        this.applyState(latest, true);
      }

      if (latest) {
        this.applyState(latest, false);
      }
      this.notice = await reloadImeNotice('変換設定を保存しました');
      return true;
    } catch (e) {
      this.error = errorText(e);
      if (latest) {
        this.applyState(latest, true);
      }
      return false;
    } finally {
      this.installing = null;
      this.progress = null;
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
      this.notice = await reloadImeNotice('最新の Mozc 辞書をインストールしました');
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
      this.notice = await reloadImeNotice(`zenz (${variant}) をインストールしました`);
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
