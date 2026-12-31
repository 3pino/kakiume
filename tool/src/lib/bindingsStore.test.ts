import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BindingContext, BindingLineText } from './api';

const api = vi.hoisted(() => ({
  bindingsCommands: vi.fn(),
  romajiKeyNames: vi.fn(),
  bindingsStandard: vi.fn(),
  bindingsTables: vi.fn(),
  bindingsLoad: vi.fn(),
  bindingsDefault: vi.fn(),
  bindingsCheck: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

const row = (context: BindingContext, keys: string, command: string, kind: 'binding' | 'standard' = 'binding'): BindingLineText => ({
  kind,
  text: kind === 'binding' ? `${context}\t${keys}\t${command}` : '',
  context,
  keys,
  command,
  edited: false,
});
const standard = [1, 2, 3].map((n) => row('conversion', `N${n}`, `candidate_${n}`, 'standard'));
const basic = [row('conversion', 'Space', 'candidate_next'), row('conversion', 'Enter', 'commit')];

/** The page with a file of these lines */
async function open(...lines: BindingLineText[]) {
  vi.resetModules();
  api.bindingsLoad.mockResolvedValue({ path: '/x/bindings.tsv', stamp: 'a', lines: lines.map((l) => ({ ...l })) });
  const { bindings } = await import('./bindings.svelte');
  await bindings.load();
  return bindings;
}
type Store = Awaited<ReturnType<typeof open>>;

/** The conversion rows on screen */
const shown = (bindings: Store) => bindings.rowsOf('conversion').map((l) => `${l.keys} ${l.command}`);
/** What saving writes of the candidate keys: the lines of the user's own, not the standard ones */
const candidates = (bindings: Store) =>
  bindings.lines.filter((l) => l.kind === 'binding' && /^candidate_\d/.test(l.command)).map((l) => `${l.keys} ${l.command}`);
const find = (bindings: Store, command: string, keys?: string) =>
  bindings.lines.find((l) => l.command === command && (keys === undefined || l.keys === keys))!;

describe('the standard candidate keys on the key assignments page', () => {
  beforeEach(() => {
    api.bindingsCommands.mockResolvedValue(['commit', 'convert', 'candidate_next', 'candidate_1', 'candidate_2', 'candidate_3', 'katakana'].map((name) => ({ name })));
    api.romajiKeyNames.mockResolvedValue([]);
    api.bindingsTables.mockResolvedValue([]);
    api.bindingsStandard.mockResolvedValue(standard);
    api.bindingsDefault.mockImplementation(async () => basic.map((l) => ({ ...l })));
    api.bindingsCheck.mockResolvedValue(null);
  });

  it('shows them without making them part of the file', async () => {
    const bindings = await open(...basic);
    expect(shown(bindings)).toEqual(['Space candidate_next', 'N1 candidate_1', 'N2 candidate_2', 'N3 candidate_3', 'Enter commit']);
    expect(candidates(bindings)).toEqual([]);
    expect(bindings.dirty).toBe(false);
  });

  it('writes nothing about them when another line changes', async () => {
    const bindings = await open(...basic);
    bindings.setKeys(find(bindings, 'commit'), 'Tab');
    await bindings.resetToDefault();
    expect(candidates(bindings)).toEqual([]);
    expect(bindings.unsaved()).toBeNull();
  });

  it('writes a key the user changes, and nothing once it is the standard one again', async () => {
    const bindings = await open(...basic);
    bindings.setKeys(find(bindings, 'candidate_2'), 'S');
    expect(candidates(bindings)).toEqual(['S candidate_2']);
    expect(bindings.dirty).toBe(true);
    bindings.setKeys(find(bindings, 'candidate_2'), 'N2');
    expect(candidates(bindings)).toEqual([]);
    expect(bindings.dirty).toBe(false);
  });

  it('writes that a place has no key when its row is removed', async () => {
    const bindings = await open(...basic);
    bindings.removeRow(find(bindings, 'candidate_2'));
    expect(candidates(bindings)).toEqual(['- candidate_2']);
    expect(shown(bindings)).not.toContain('N2 candidate_2');
    expect(shown(bindings)).not.toContain('- candidate_2');
    bindings.undo();
    expect(candidates(bindings)).toEqual([]);
    expect(shown(bindings)).toContain('N2 candidate_2');
  });

  it('keeps the standard key beside one added for the same place', async () => {
    const bindings = await open(...basic);
    const added = bindings.addRow('conversion');
    bindings.setKeys(added, 'A');
    bindings.setCommand(added, 'candidate_1');
    expect(candidates(bindings).sort()).toEqual(['A candidate_1', 'N1 candidate_1']);
    bindings.removeRow(find(bindings, 'candidate_1', 'A'));
    expect(candidates(bindings)).toEqual([]);
    expect(bindings.dirty).toBe(false);
  });

  it('gives up the row whose key gets another use, and brings it back when the key is free', async () => {
    const bindings = await open(...basic);
    const added = bindings.addRow('conversion');
    bindings.setCommand(added, 'katakana');
    bindings.setKeys(added, 'N1');
    expect(shown(bindings)).not.toContain('N1 candidate_1');
    expect(candidates(bindings)).toEqual([]);
    bindings.removeRow(added);
    expect(shown(bindings)).toContain('N1 candidate_1');
    expect(bindings.dirty).toBe(false);
  });

  it('leaves the lines already in the file as they are', async () => {
    const bindings = await open(...basic, row('conversion', 'N1', 'candidate_1'), row('conversion', 'N2', 'candidate_2'));
    expect(candidates(bindings)).toEqual(['N1 candidate_1', 'N2 candidate_2']);
    expect(shown(bindings)).toContain('N3 candidate_3');
    expect(bindings.dirty).toBe(false);
    bindings.setKeys(find(bindings, 'commit'), 'Tab');
    expect(bindings.lines.filter((l) => l.command.startsWith('candidate_')).every((l) => !l.edited)).toBe(true);
    bindings.removeRow(find(bindings, 'candidate_1'));
    expect(candidates(bindings)).toEqual(['- candidate_1', 'N2 candidate_2']);
  });
});
