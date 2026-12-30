import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConversionPageState } from './api';

const sampleState = (overrides: Partial<ConversionPageState> = {}): ConversionPageState => ({
  settingsPath: '/home/u/.3pino-works/kakiume/settings.jsonc',
  settingsExists: true,
  editable: true,
  dictionaryPath: null,
  dictionaryExists: false,
  dictionaryHasPos: null,
  customDictionariesDir: '/home/u/.3pino-works/kakiume/custom-dictionaries',
  extraDictionaries: [
    {
      id: 'ut-basic',
      name: 'UT 辞書（基本: Wikipedia・人名・地名）',
      description: 'mozcdic-ut の Wikipedia・人名・地名・郵便番号データを追加します（utuhiro78）。',
      relativePath: 'dictionaries/ut-basic.kdict',
      resolvedPath: '/home/u/.3pino-works/kakiume/dictionaries/ut-basic.kdict',
      installed: false,
      enabled: false,
    },
  ],
  customDictionaries: [],
  options: {
    backend: 'zenz',
    model: '',
    modelResolved: '/home/u/.3pino-works/kakiume/models/zenz-v3.2-small-Q5_K_M.gguf',
    modelExists: false,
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
  },
  ...overrides,
});

const api = vi.hoisted(() => ({
  conversionLoad: vi.fn(),
  conversionSave: vi.fn(),
  conversionInstallMozc: vi.fn(),
  conversionInstallExtraDictionary: vi.fn(),
  conversionRemoveExtraDictionary: vi.fn(),
  conversionSetDictionaryEnabled: vi.fn(),
  conversionValidateCustomTsv: vi.fn(),
  conversionSaveCustomDictionaries: vi.fn(),
  conversionOpenCustomDictionariesFolder: vi.fn(),
  conversionInstallZenz: vi.fn(),
  reloadIme: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { conversion, validateConversion } from './conversion.svelte';

describe('変換ページの状態管理', () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    api.conversionLoad.mockResolvedValue(sampleState());
    api.conversionSave.mockImplementation(async (opts) =>
      sampleState({ options: { ...sampleState().options, ...opts } }),
    );
    api.conversionInstallMozc.mockResolvedValue(
      sampleState({
        dictionaryPath: '/home/u/.3pino-works/kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
      }),
    );
    api.conversionInstallExtraDictionary.mockResolvedValue(
      sampleState({
        dictionaryPath: '/home/u/.3pino-works/kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
        extraDictionaries: [
          {
            ...sampleState().extraDictionaries[0],
            installed: true,
            enabled: true,
          },
        ],
      }),
    );
    api.conversionSetDictionaryEnabled.mockImplementation(async (target, enabled) => {
      if (target.startsWith('custom-dictionaries/')) {
        return sampleState({
          customDictionaries: [
            {
              name: target.split('/').pop() ?? target,
              relativePath: target,
              resolvedPath: `/home/u/.3pino-works/kakiume/${target}`,
              enabled,
            },
          ],
        });
      }
      return sampleState({
        dictionaryPath: '/home/u/.3pino-works/kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
        extraDictionaries: [
          {
            ...sampleState().extraDictionaries[0],
            installed: true,
            enabled,
          },
        ],
      });
    });
    api.conversionRemoveExtraDictionary.mockResolvedValue(
      sampleState({
        dictionaryPath: '/home/u/.3pino-works/kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
      }),
    );
    api.conversionValidateCustomTsv.mockImplementation(async (input) => ({
      name: input.name ?? input.path?.split('/').pop() ?? 'custom.tsv',
      entries: 3,
    }));
    api.conversionSaveCustomDictionaries.mockImplementation(async (adds, removals) => {
      const removed = new Set(removals);
      const customDictionaries = adds
        .filter((a: { name?: string }) => a.name && !removed.has(a.name))
        .map((a: { name?: string }) => ({
          name: a.name!,
          relativePath: `custom-dictionaries/${a.name!}`,
          resolvedPath: `/home/u/.3pino-works/kakiume/custom-dictionaries/${a.name!}`,
          enabled: true,
        }));
      return sampleState({ customDictionaries });
    });
    api.conversionInstallZenz.mockResolvedValue(
      sampleState({
        options: {
          ...sampleState().options,
          model: 'models/zenz-v3.2-small-Q5_K_M.gguf',
          modelResolved: '/home/u/.3pino-works/kakiume/models/zenz-v3.2-small-Q5_K_M.gguf',
          modelExists: true,
          modelVersion: 'v3.2',
        },
      }),
    );
    api.reloadIme.mockResolvedValue('done');
    await conversion.load();
  });

  it('編集・既定値戻し・破棄・バリデーションができる', () => {
    expect(conversion.dirty).toBe(false);
    conversion.draft!.threads = 8;
    expect(conversion.dirty).toBe(true);
    conversion.discard();
    expect(conversion.draft!.threads).toBe(2);
    expect(conversion.dirty).toBe(false);

    conversion.draft!.threads = 99;
    expect(validateConversion(conversion.draft)).toContain('1〜64');
    conversion.resetDefaults();
    expect(conversion.draft!.threads).toBe(2);
    expect(conversion.problem).toBeNull();
  });

  it('保存すると settings.jsonc を更新する（IME は再起動しない）', async () => {
    conversion.draft!.backend = 'dictionary';
    conversion.draft!.margin = 2.5;
    expect(await conversion.save()).toBe(true);
    expect(api.conversionSave).toHaveBeenCalledWith(
      expect.objectContaining({ backend: 'dictionary', margin: 2.5 }),
    );
    expect(api.reloadIme).not.toHaveBeenCalled();
    expect(conversion.dirty).toBe(false);
    expect(conversion.notice).toBe('変換設定を保存しました');
  });

  it('Mozc 辞書と zenz モデルのインストールで状態が更新される', async () => {
    expect(await conversion.installMozc()).toBe(true);
    expect(conversion.page?.dictionaryExists).toBe(true);
    expect(conversion.notice).toContain('Mozc 辞書');

    expect(await conversion.installZenz('v3.2')).toBe(true);
    expect(api.conversionInstallZenz).toHaveBeenCalledWith('v3.2');
    expect(conversion.draft?.modelVersion).toBe('v3.2');
    expect(conversion.page?.options.modelExists).toBe(true);
    expect(conversion.notice).toContain('zenz (v3.2)');
  });

  it('追加辞書のインストール・有効無効・削除は保存を押すまで保留される', async () => {
    const dict = conversion.page!.extraDictionaries[0];
    conversion.stageExtraAction(dict, 'install');
    conversion.stageDictionaryEnabled(dict.relativePath, true, false);

    expect(conversion.dirty).toBe(true);
    expect(conversion.extraPendingCount).toBe(2);
    expect(api.conversionInstallExtraDictionary).not.toHaveBeenCalled();
    expect(api.conversionSetDictionaryEnabled).not.toHaveBeenCalled();

    expect(await conversion.save()).toBe(true);
    expect(api.conversionInstallExtraDictionary).toHaveBeenCalledWith('ut-basic');
    expect(api.conversionSetDictionaryEnabled).toHaveBeenCalledWith('dictionaries/ut-basic.kdict', false);
    expect(conversion.dirty).toBe(false);
    expect(conversion.page?.extraDictionaries[0].installed).toBe(true);
    expect(conversion.page?.extraDictionaries[0].enabled).toBe(false);

    conversion.stageExtraAction(conversion.page!.extraDictionaries[0], 'remove');
    expect(conversion.dirty).toBe(true);
    expect(api.conversionRemoveExtraDictionary).not.toHaveBeenCalled();

    expect(await conversion.save()).toBe(true);
    expect(api.conversionRemoveExtraDictionary).toHaveBeenCalledWith('ut-basic');
    expect(conversion.page?.extraDictionaries[0].installed).toBe(false);
  });

  it('カスタム TSV 辞書の追加・有効無効・削除も保存を押すまで保留され discard で戻る', async () => {
    const added = await conversion.stageCustomFiles([{ name: 'my.tsv', content: 'てすと\tテスト\n' }]);
    expect(added).toBe(1);
    conversion.stageDictionaryEnabled('custom-dictionaries/my.tsv', true, false);
    expect(conversion.customPendingCount).toBe(2);
    expect(conversion.dirty).toBe(true);
    expect(api.conversionSaveCustomDictionaries).not.toHaveBeenCalled();

    conversion.discard();
    expect(conversion.dirty).toBe(false);
    expect(conversion.customPendingCount).toBe(0);

    await conversion.stageCustomFiles([{ path: '/tmp/drop.tsv' }]);
    conversion.stageDictionaryEnabled('custom-dictionaries/drop.tsv', true, false);
    expect(await conversion.save()).toBe(true);
    expect(api.conversionSaveCustomDictionaries).toHaveBeenCalledWith(
      [{ name: 'drop.tsv', path: '/tmp/drop.tsv', content: undefined }],
      [],
    );
    expect(api.conversionSetDictionaryEnabled).toHaveBeenCalledWith('custom-dictionaries/drop.tsv', false);
    expect(conversion.page?.customDictionaries?.[0].name).toBe('drop.tsv');
    expect(conversion.page?.customDictionaries?.[0].enabled).toBe(false);

    conversion.stageCustomRemove('drop.tsv', true);
    expect(conversion.dirty).toBe(true);
    expect(await conversion.save()).toBe(true);
    expect(api.conversionSaveCustomDictionaries).toHaveBeenLastCalledWith([], ['drop.tsv']);
    expect(conversion.page?.customDictionaries).toEqual([]);
  });

  it('編集中の変更がある状態で load(true) しても下書きと保留中辞書変更が消えない', async () => {
    conversion.draft!.threads = 6;
    conversion.stageExtraAction(conversion.page!.extraDictionaries[0], 'install');
    expect(conversion.dirty).toBe(true);
    await conversion.load(true);
    expect(conversion.draft!.threads).toBe(6);
    expect(conversion.pendingExtraAction('ut-basic')).toBe('install');
    expect(conversion.dirty).toBe(true);
  });
});
