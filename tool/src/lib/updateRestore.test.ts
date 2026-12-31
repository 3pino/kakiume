import { createUpdateRestart, type HookRequest } from '@3pino/app-kit-web/core/updateRestart';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConversionPageState, LineText } from './api';

const api = vi.hoisted(() => ({
  dictionaryLoad: vi.fn(),
  dictionaryCheck: vi.fn(),
  dictionarySave: vi.fn(),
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
  bindingsStandard: vi.fn(),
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
  const [{ keepEdits, hasUnsavedEdits }, { saveForClose }, { dictionary }, { romaji }, { symbols }, { bindings }, { conversion }] =
    await Promise.all([
      import('./updateRestore'),
      import('./saveForClose'),
      import('./dictionary.svelte'),
      import('./romaji.svelte'),
      import('./symbols.svelte'),
      import('./bindings.svelte'),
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
  return { dictionary, romaji, symbols, bindings, conversion, hasUnsavedEdits, saveForClose, save };
}

const words = (...surfaces: string[]) => ({ words: surfaces.map((surface) => ({ ...word, surface })), skipped: 0 });
const surfaces = (dictionary: { rows: { word: { surface: string } }[] }) => dictionary.rows.map((r) => r.word.surface);

describe('unsaved edits kept across an update', () => {
  beforeEach(() => {
    // Made anew each time: in the node environment $state is the plain value, so edits write into what was given
    api.dictionaryLoad.mockReset().mockImplementation(async () => ({ words: [{ ...word }], skipped: 0 }));
    api.dictionaryCheck.mockResolvedValue([]);
    api.dictionarySave.mockReset().mockResolvedValue(undefined);
    api.romajiKeyNames.mockResolvedValue([]);
    api.romajiTables.mockResolvedValue([]);
    api.romajiLoad.mockReset().mockImplementation(async () => ({ path: '/x/romaji.tsv', stamp: 'a', lines: table('説明') }));
    api.romajiCheck.mockResolvedValue(null);
    api.romajiStamp.mockResolvedValue('a');
    api.symbolsTables.mockResolvedValue([]);
    api.symbolsLoad.mockReset().mockImplementation(async () => ({ path: '/x/symbols.tsv', stamp: 'a', lines: [] }));
    api.symbolsCheck.mockResolvedValue(null);
    api.symbolsStamp.mockResolvedValue('a');
    api.bindingsCommands.mockResolvedValue([]);
    api.bindingsTables.mockResolvedValue([]);
    api.bindingsLoad.mockReset().mockImplementation(async () => ({ path: '/x/bindings.tsv', stamp: 'a', lines: [] }));
    api.bindingsCheck.mockResolvedValue(null);
    api.bindingsStamp.mockResolvedValue('a');
    api.bindingsStandard.mockResolvedValue([]);
    api.conversionLoad.mockReset().mockImplementation(async () => page());
  });

  it('saves the words registered while the table was edited along with it', async () => {
    api.dictionaryLoad.mockImplementation(async () => words('猫', '犬'));
    const { dictionary } = await launch(null);
    await dictionary.load();
    dictionary.rows[0].word.surface = '寝子';
    dictionary.remove(dictionary.rows[1].key);
    // The word registration window adds one to the file
    api.dictionaryLoad.mockImplementation(async () => words('猫', '犬', 'ネコ'));
    expect(await dictionary.save()).toBe(true);
    // The word removed here stays removed, the old form of the edited one does not come back
    expect(api.dictionarySave.mock.calls[0][0].map((w: { surface: string }) => w.surface)).toEqual(['寝子', 'ネコ']);
    expect(surfaces(dictionary)).toEqual(['寝子', 'ネコ']);
    expect(dictionary.dirty).toBe(false);
  });

  it('lets a registered word that was taken in be removed after a failed save', async () => {
    const { dictionary } = await launch(null);
    await dictionary.load();
    dictionary.rows[0].word.surface = '寝子';
    api.dictionaryLoad.mockImplementation(async () => words('猫', 'ネコ'));
    api.dictionarySave.mockRejectedValueOnce('full');
    expect(await dictionary.save()).toBe(false);
    expect(surfaces(dictionary)).toEqual(['寝子', 'ネコ']);
    dictionary.remove(dictionary.rows[1].key);
    expect(await dictionary.save()).toBe(true);
    expect(api.dictionarySave.mock.calls[1][0].map((w: { surface: string }) => w.surface)).toEqual(['寝子']);
    expect(surfaces(dictionary)).toEqual(['寝子']);
  });

  it('brings the table back with the words registered in the meantime', async () => {
    const before = await launch(null);
    await before.dictionary.load();
    before.dictionary.rows[0].word.surface = '寝子';
    const kept = await before.save();

    api.dictionaryLoad.mockImplementation(async () => words('猫', 'ネコ'));
    const after = await launch(kept);
    expect(surfaces(after.dictionary)).toEqual(['寝子', 'ネコ']);
    expect(after.dictionary.dirty).toBe(true);
    expect(await after.dictionary.save()).toBe(true);
    expect(api.dictionarySave.mock.calls[0][0].map((w: { surface: string }) => w.surface)).toEqual(['寝子', 'ネコ']);
  });

  it('compares with what the edits were made on when the file cannot be read after the update', async () => {
    api.dictionaryLoad.mockImplementation(async () => words('猫', '犬'));
    const before = await launch(null);
    await before.dictionary.load();
    before.dictionary.remove(before.dictionary.rows[1].key);
    const kept = await before.save();

    api.dictionaryLoad.mockRejectedValue('busy');
    const after = await launch(kept);
    expect(surfaces(after.dictionary)).toEqual(['猫']);
    // Not written over a file that cannot be read
    expect(await after.dictionary.save()).toBe(false);
    expect(api.dictionarySave).not.toHaveBeenCalled();
    api.dictionaryLoad.mockImplementation(async () => words('猫', '犬', 'ネコ'));
    expect(await after.dictionary.save()).toBe(true);
    expect(surfaces(after.dictionary)).toEqual(['猫', 'ネコ']);
  });

  it('keeps only the settings that were changed', async () => {
    const before = await launch(null);
    await before.conversion.load(true);
    before.conversion.draft!.threads = 4;
    const kept = await before.save();
    expect(kept!.conversion).toMatchObject({ options: { threads: 4 } });
    expect(Object.keys((kept!.conversion as { options: object }).options)).toEqual(['threads']);

    // settings.jsonc was edited by hand in the meantime
    api.conversionLoad.mockImplementation(async () => ({ ...page(), options: { ...page().options, margin: 3 } }));
    const after = await launch(kept);
    expect(after.conversion.draft).toMatchObject({ threads: 4, margin: 3 });
    expect(after.conversion.optionsDirty).toBe(true);
  });

  it('keeps the settings for the next update when they cannot be read', async () => {
    const before = await launch(null);
    await before.conversion.load(true);
    before.conversion.draft!.threads = 4;
    const kept = await before.save();

    vi.spyOn(console, 'warn').mockImplementation(() => {});
    api.conversionLoad.mockRejectedValue('busy');
    const after = await launch(kept);
    expect(after.hasUnsavedEdits()).toBe(false);
    expect(await after.save()).toEqual(kept);
    vi.restoreAllMocks();
  });

  it('brings the symbols and the key bindings back', async () => {
    const before = await launch(null);
    await before.symbols.load();
    await before.bindings.load();
    before.symbols.lines = [{ key: 100, kind: 'comment', section: '', text: '# 記号', items: [], edited: false }];
    before.bindings.lines = [{ key: 100, kind: 'comment', text: '# キー', context: '', keys: '', command: '', edited: false }];
    const kept = await before.save();
    expect(Object.keys(kept!).sort()).toEqual(['bindings', 'symbols']);

    const after = await launch(kept);
    expect(after.symbols.dirty).toBe(true);
    expect(after.bindings.dirty).toBe(true);
    await after.symbols.open();
    await after.bindings.open();
    expect(await after.save()).toEqual(kept);
  });

  it('does not write over a file changed outside when saving to close', async () => {
    api.dictionaryLoad.mockImplementation(async () => words('猫'));
    const before = await launch(null);
    await before.romaji.load();
    before.romaji.memo = '直した説明';
    const kept = await before.save();

    const after = await launch(kept);
    await after.dictionary.load();
    after.dictionary.rows[0].word.surface = '寝子';
    // The romaji page was opened once, then left
    await after.romaji.open();
    api.romajiStamp.mockResolvedValue('b');
    expect(await after.saveForClose('dictionary')).toBe('romaji');
    expect(api.dictionarySave).toHaveBeenCalledTimes(1);
    expect(after.romaji.external).toBe(true);
    // Showing the page keeps the edits
    await after.romaji.open();
    expect(after.romaji.memo).toBe('直した説明\n');
    expect(after.romaji.dirty).toBe(true);
    expect(after.romaji.external).toBe(true);
    api.romajiStamp.mockResolvedValue('a');
  });

  it('closes after saving everything', async () => {
    const { dictionary, saveForClose } = await launch(null);
    await dictionary.load();
    dictionary.rows[0].word.surface = '寝子';
    expect(await saveForClose('dictionary')).toBe('saved');
    api.dictionarySave.mockRejectedValue('full');
    dictionary.rows[0].word.surface = '猫';
    expect(await saveForClose('dictionary')).toBe('failed');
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
