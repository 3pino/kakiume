import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConversionPageState } from './api';

const sampleState = (overrides: Partial<ConversionPageState> = {}): ConversionPageState => ({
  settingsPath: '/home/u/.kakiume/settings.jsonc',
  settingsExists: true,
  editable: true,
  dictionaryPath: null,
  dictionaryExists: false,
  dictionaryHasPos: null,
  extraDictionaries: [
    {
      id: 'ut-basic',
      name: 'UT 辞書（基本: Wikipedia・人名・地名）',
      description: 'mozcdic-ut の Wikipedia・人名・地名・郵便番号データを追加します（utuhiro78）。',
      relativePath: 'dictionaries/ut-basic.kdict',
      resolvedPath: '/home/u/.kakiume/dictionaries/ut-basic.kdict',
      installed: false,
      enabled: false,
    },
  ],
  customDictionaries: [],
  options: {
    backend: 'zenz',
    model: '',
    modelResolved: '/home/u/.kakiume/models/zenz-v3.2-small-Q5_K_M.gguf',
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
  conversionInstallZenz: vi.fn(),
  reloadIme: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { conversion, validateConversion } from './conversion.svelte';

describe('変換ページの状態管理', () => {
  beforeEach(async () => {
    api.conversionLoad.mockResolvedValue(sampleState());
    api.conversionSave.mockImplementation(async (opts) =>
      sampleState({ options: { ...sampleState().options, ...opts } }),
    );
    api.conversionInstallMozc.mockResolvedValue(
      sampleState({
        dictionaryPath: '/home/u/.kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
      }),
    );
    api.conversionInstallExtraDictionary.mockResolvedValue(
      sampleState({
        dictionaryPath: '/home/u/.kakiume/dictionaries/mozc.kdict',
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
    api.conversionSetDictionaryEnabled.mockImplementation(async (_target, enabled) =>
      sampleState({
        dictionaryPath: '/home/u/.kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
        extraDictionaries: [
          {
            ...sampleState().extraDictionaries[0],
            installed: true,
            enabled,
          },
        ],
      }),
    );
    api.conversionRemoveExtraDictionary.mockResolvedValue(
      sampleState({
        dictionaryPath: '/home/u/.kakiume/dictionaries/mozc.kdict',
        dictionaryExists: true,
        dictionaryHasPos: true,
      }),
    );
    api.conversionInstallZenz.mockResolvedValue(
      sampleState({
        options: {
          ...sampleState().options,
          model: 'models/zenz-v3.2-small-Q5_K_M.gguf',
          modelResolved: '/home/u/.kakiume/models/zenz-v3.2-small-Q5_K_M.gguf',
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

  it('保存すると settings.jsonc を更新して IME を再起動する', async () => {
    conversion.draft!.backend = 'dictionary';
    conversion.draft!.margin = 2.5;
    expect(await conversion.save()).toBe(true);
    expect(api.conversionSave).toHaveBeenCalledWith(
      expect.objectContaining({ backend: 'dictionary', margin: 2.5 }),
    );
    expect(api.reloadIme).toHaveBeenCalled();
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

  it('追加辞書のインストールと ON/OFF 切り替えと削除で状態と通知が更新される', async () => {
    expect(
      await conversion.installExtraDictionary('ut-basic', 'UT 辞書（基本: Wikipedia・人名・地名）'),
    ).toBe(true);
    expect(api.conversionInstallExtraDictionary).toHaveBeenCalledWith('ut-basic');
    expect(conversion.page?.extraDictionaries[0].installed).toBe(true);
    expect(conversion.page?.extraDictionaries[0].enabled).toBe(true);
    expect(conversion.notice).toContain('UT 辞書');

    expect(
      await conversion.setDictionaryEnabled(
        'dictionaries/ut-basic.kdict',
        'UT 辞書（基本: Wikipedia・人名・地名）',
        false,
      ),
    ).toBe(true);
    expect(api.conversionSetDictionaryEnabled).toHaveBeenCalledWith('dictionaries/ut-basic.kdict', false);
    expect(conversion.page?.extraDictionaries[0].enabled).toBe(false);
    expect(conversion.notice).toContain('無効');

    expect(
      await conversion.setDictionaryEnabled(
        'dictionaries/ut-basic.kdict',
        'UT 辞書（基本: Wikipedia・人名・地名）',
        true,
      ),
    ).toBe(true);
    expect(conversion.page?.extraDictionaries[0].enabled).toBe(true);
    expect(conversion.notice).toContain('有効');

    expect(
      await conversion.removeExtraDictionary('ut-basic', 'UT 辞書（基本: Wikipedia・人名・地名）'),
    ).toBe(true);
    expect(api.conversionRemoveExtraDictionary).toHaveBeenCalledWith('ut-basic');
    expect(conversion.page?.extraDictionaries[0].installed).toBe(false);
    expect(conversion.notice).toContain('削除しました');
  });

  it('編集中の変更がある状態で load(true) しても下書きが消えない', async () => {
    conversion.draft!.threads = 6;
    expect(conversion.dirty).toBe(true);
    await conversion.load(true);
    expect(conversion.draft!.threads).toBe(6);
    expect(conversion.dirty).toBe(true);
  });
});
