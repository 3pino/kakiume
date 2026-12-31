import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { OnboardingState } from './api';

const api = vi.hoisted(() => ({
  onboardingState: vi.fn(),
  onboardingLayout: vi.fn(),
  onboardingToggle: vi.fn(),
  onboardingFinish: vi.fn(),
  imeState: vi.fn(),
  imeAdd: vi.fn(),
  imeEnableFcitx: vi.fn(),
  conversionInstallMozc: vi.fn(),
  conversionInstallZenz: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('./start.svelte', () => ({ loadStart: vi.fn() }));

const state = (overrides: Partial<OnboardingState> = {}): OnboardingState => ({
  first: true,
  windows: false,
  englishKeyboard: false,
  layout: 'romaji',
  dictionary: false,
  model: false,
  toggle: null,
  ...overrides,
});

const settled = () => new Promise((done) => setTimeout(done, 0));

async function fresh() {
  vi.resetModules();
  return (await import('./onboarding.svelte')).onboarding;
}

describe('初期設定', () => {
  let files: OnboardingState;
  beforeEach(() => {
    vi.clearAllMocks();
    files = state();
    api.onboardingState.mockImplementation(async () => ({ ...files }));
    api.imeState.mockResolvedValue({ added: false, fcitxDisabled: false });
    api.imeAdd.mockResolvedValue({ added: true, fcitxDisabled: false });
    api.conversionInstallMozc.mockImplementation(async () => (files.dictionary = true));
    api.conversionInstallZenz.mockImplementation(async () => (files.model = true));
  });

  it('初めての起動は、開いた時点で辞書とモデルを入れ、入力方式に追加する', async () => {
    const onboarding = await fresh();
    await onboarding.start();
    await settled();
    expect(onboarding.mode).toBe('first');
    expect(api.conversionInstallMozc).toHaveBeenCalledTimes(1);
    expect(api.conversionInstallZenz).toHaveBeenCalledTimes(1);
    expect(api.imeAdd).toHaveBeenCalledTimes(1);
    expect(onboarding.installed('mozc') && onboarding.installed('zenz')).toBe(true);
  });

  it('初めての起動でなければ開かず、開いても何も変えない', async () => {
    files = state({ first: false });
    const onboarding = await fresh();
    await onboarding.start();
    expect(onboarding.mode).toBeNull();

    await onboarding.open('again');
    await settled();
    await onboarding.chooseLayout('kana');
    await onboarding.chooseToggle('Shift>Space');
    await onboarding.finish();
    for (const change of [
      api.conversionInstallMozc,
      api.conversionInstallZenz,
      api.imeAdd,
      api.onboardingLayout,
      api.onboardingToggle,
      api.onboardingFinish,
    ]) {
      expect(change).not.toHaveBeenCalled();
    }
    expect(onboarding.mode).toBeNull();
  });

  it('Fcitx 5 が無効なら、有効にしてから追加する', async () => {
    api.imeState.mockResolvedValue({ added: false, fcitxDisabled: true });
    api.imeEnableFcitx.mockResolvedValue({ added: false, fcitxDisabled: false });
    const onboarding = await fresh();
    await onboarding.start();
    await settled();
    expect(api.imeAdd).not.toHaveBeenCalled();
    await onboarding.enableFcitx();
    expect(api.imeAdd).toHaveBeenCalledTimes(1);
  });

  it('失敗した方だけを、理由を残して、もう一度ダウンロードできる', async () => {
    api.conversionInstallMozc.mockRejectedValueOnce('error sending request for url (x)');
    const onboarding = await fresh();
    await onboarding.start();
    await settled();
    expect(onboarding.errors.mozc).toBe('通信できません');
    expect(onboarding.installed('zenz')).toBe(true);
    await onboarding.download('mozc');
    expect(onboarding.errors.mozc).toBeUndefined();
    expect(onboarding.installed('mozc')).toBe(true);
    expect(api.conversionInstallZenz).toHaveBeenCalledTimes(1);
  });
});
