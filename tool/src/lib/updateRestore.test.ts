import { createUpdateRestart, type HookRequest } from '@3pino/app-kit-web/core/updateRestart';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConversionPageState, LineText } from './api';

const api = vi.hoisted(() => ({
  dictionaryLoad: vi.fn(),
  dictionaryCheck: vi.fn(),
  romajiKeyNames: vi.fn(),
  romajiTables: vi.fn(),
  romajiLoad: vi.fn(),
  romajiCheck: vi.fn(),
  romajiStamp: vi.fn(),
  symbolsTables: vi.fn(),
  symbolsLoad: vi.fn(),
  symbolsCheck: vi.fn(),
  symbolsStamp: vi.fn(),
  bindingsCommands: vi.fn(),
  bindingsTables: vi.fn(),
  bindingsLoad: vi.fn(),
  bindingsCheck: vi.fn(),
  bindingsStamp: vi.fn(),
  conversionLoad: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

const line = (kind: LineText['kind'], text: string): LineText => ({ kind, text, keys: [], outputs: [], pendings: [], options: [], comment: '', edited: false });
const table = (memo: string) => [line('comment', `# ${memo}`), line('blank', ''), line('heading', '[romaji]')];
const word = { reading: 'ねこ', surface: '猫', pos: '名詞', comment: '' };
const page = (): ConversionPageState => ({
  settingsPath: '/x/settings.jsonc',
  settingsExists: true,
  editable: true,
  dictionaryPath: null,
  dictionaryExists: false,
  dictionaryHasPos: null,
  customDictionariesDir: '/x/custom-dictionaries',
  extraDictionaries: [],
  customDictionaries: [],
  options: {
    backend: 'zenz',
    model: '',
    modelResolved: '/x/models/zenz.gguf',
    modelExists: false,
    modelVersion: 'v3.2',
    inferenceLimit: 2,
    candidates: 0,
    threads: 2,
    gpuLayers: 0,
    margin: 1,
    liveWindow: 15,
    liveContext: 15,
    english: true,
    numbers: true,
  },
});

/** One launch of the tool: its own stores, and the plugin's side of the saving and restoring */
async function launch(keep: Record<string, unknown> | null) {
  vi.resetModules();
  const [{ keepEdits, hasUnsavedEdits }, { dictionary }, { romaji }, { conversion }] = await Promise.all([
    import('./updateRestore'),
    import('./dictionary.svelte'),
    import('./romaji.svelte'),
    import('./conversion.svelte'),
  ]);
  let ask: (request: HookRequest) => void = () => {};
  let answered: { keep: Record<string, unknown> | null } | null = null;
  const registry = createUpdateRestart({
    available: () => true,
    async invoke<T>(command: string, args?: Record<string, unknown>) {
      if (command === 'finish_hook') answered = args!.saved as typeof answered;
      return { restored: keep !== null, state: null, keep } as T;
    },
    async channel(onRequest) {
      ask = onRequest;
      return {};
    },
  });
  await keepEdits(registry);
  /** What the plugin keeps when the tool quits */
  const save = async () => {
    answered = null;
    ask({ id: 1, phase: 'save' });
    await vi.waitFor(() => expect(answered).not.toBeNull());
    return answered!.keep;
  };
  return { dictionary, romaji, conversion, hasUnsavedEdits, save };
}

describe('unsaved edits kept across an update', () => {
  beforeEach(() => {
    // Made anew each time: in the node environment $state is the plain value, so edits write into what was given
    api.dictionaryLoad.mockReset().mockImplementation(async () => ({ words: [{ ...word }], skipped: 0 }));
    api.dictionaryCheck.mockResolvedValue([]);
    api.romajiKeyNames.mockResolvedValue([]);
    api.romajiTables.mockResolvedValue([]);
    api.romajiLoad.mockReset().mockImplementation(async () => ({ path: '/x/romaji.tsv', stamp: 'a', lines: table('説明') }));
    api.romajiCheck.mockResolvedValue(null);
    api.romajiStamp.mockResolvedValue('a');
    api.conversionLoad.mockReset().mockImplementation(async () => page());
  });

  it('keeps nothing without edits', async () => {
    const before = await launch(null);
    await before.dictionary.load();
    expect(before.hasUnsavedEdits()).toBe(false);
    expect(await before.save()).toBeNull();
  });

  it('brings them back unsaved, and the first opening of a page does not read over them', async () => {
    const before = await launch(null);
    await before.dictionary.load();
    await before.romaji.load();
    await before.conversion.load(true);
    before.dictionary.rows[0].word.surface = '寝子';
    before.romaji.memo = '直した説明';
    before.conversion.draft!.threads = 4;
    before.conversion.stageCustomRemove('a.tsv', true);
    expect(before.hasUnsavedEdits()).toBe(true);
    const kept = await before.save();
    expect(Object.keys(kept!).sort()).toEqual(['conversion', 'dictionary', 'romaji']);

    const after = await launch(kept);
    expect(after.hasUnsavedEdits()).toBe(true);
    expect(after.dictionary.dirty).toBe(true);
    expect(after.conversion.draft!.threads).toBe(4);
    expect(after.conversion.optionsDirty).toBe(true);
    expect(after.conversion.customPendingCount).toBe(1);
    // Opening the pages keeps what was brought back
    await after.dictionary.open();
    await after.romaji.open();
    await after.conversion.load(true);
    expect(after.dictionary.rows.map((r) => r.word.surface)).toEqual(['寝子']);
    // Read again, the memo shows the blank line before [romaji] too, as after saving and loading
    expect(after.romaji.memo).toBe('直した説明\n');
    expect(after.romaji.external).toBe(false);
    expect(after.conversion.draft!.threads).toBe(4);
    // The next update keeps the same
    expect(await after.save()).toEqual(kept);
    // The second opening reads the file, as before
    await after.dictionary.open();
    expect(after.dictionary.dirty).toBe(false);
  });

  it('asks before saving over a file that changed in the meantime', async () => {
    const before = await launch(null);
    await before.romaji.load();
    before.romaji.memo = '直した説明';
    const kept = await before.save();

    api.romajiLoad.mockResolvedValue({ path: '/x/romaji.tsv', stamp: 'b', lines: table('外で直した') });
    api.romajiStamp.mockResolvedValue('b');
    const after = await launch(kept);
    expect(after.romaji.memo).toBe('直した説明\n');
    expect(after.romaji.external).toBe(true);
    expect(await after.romaji.changedOutside()).toBe(true);
  });
});
