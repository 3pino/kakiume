import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ModeLine, ModesData } from './api';

const row = (reading: string, surface: string): ModeLine => ({
  kind: 'row',
  text: `${reading}\t${surface}`,
  reading,
  surface,
  edited: false,
});
const comment: ModeLine = { kind: 'other', text: '# 表', reading: '', surface: '', edited: false };

const sample = (): ModesData => ({
  autoCommit: false,
  case: 'exact',
  modes: [{ name: 'greek_math', autoCommit: null, case: null, files: null, lines: [comment, row('alpha', 'α')] }],
});

const api = vi.hoisted(() => ({
  modesLoad: vi.fn(),
  modesStamp: vi.fn(),
  modesCheck: vi.fn(),
  modesSave: vi.fn(),
  modesBundled: vi.fn(),
  modesFiles: vi.fn(),
  modesOpen: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

import { modes } from './modes.svelte';

describe('モードの編集', () => {
  beforeEach(async () => {
    api.modesLoad.mockReset().mockResolvedValue({ data: sample(), stamp: 'a' });
    api.modesStamp.mockReset().mockResolvedValue('a');
    api.modesCheck.mockReset().mockResolvedValue(null);
    api.modesSave.mockReset().mockResolvedValue(undefined);
    api.modesBundled.mockReset().mockResolvedValue([{ name: 'math', lines: [row('sum', '∑')] }]);
    api.modesFiles.mockReset().mockResolvedValue([]);
    await modes.load();
  });

  it('is unchanged after loading, and after an edit is undone', () => {
    expect(modes.dirty).toBe(false);
    const line = modes.data.modes[0].lines[1];
    modes.setRow(line, { reading: 'a' });
    expect(modes.dirty).toBe(true);
    modes.undo();
    expect(modes.dirty).toBe(false);
    modes.redo();
    expect(modes.dirty).toBe(true);
  });

  it('saves the rows, the added modes and the defaults', async () => {
    const mode = modes.data.modes[0];
    const added = modes.addRow(mode);
    modes.setRow(added, { reading: 'beta' });
    modes.setRow(added, { surface: 'β' });
    modes.addMode('math', 'table', modes.bundled[0]);
    modes.addMode('medical', 'dictionary');
    modes.addFile(modes.data.modes[2], 'dictionaries/medical.kdict');
    modes.setDefaults({ case: 'upper', autoCommit: true });
    modes.setOptions(modes.data.modes[0], { case: 'ignore' });
    expect(await modes.save()).toBe(true);
    const saved = api.modesSave.mock.calls[0][0] as ModesData;
    expect([saved.case, saved.autoCommit]).toEqual(['upper', true]);
    expect(saved.modes.map((m) => [m.name, m.case, m.files])).toEqual([
      ['greek_math', 'ignore', null],
      ['math', null, null],
      ['medical', null, ['dictionaries/medical.kdict']],
    ]);
    expect(saved.modes[0].lines.map((l) => [l.kind, l.reading, l.edited])).toEqual([
      ['other', '', false],
      ['row', 'alpha', false],
      ['row', 'beta', true],
    ]);
  });

  it('adds the bundled rows a table does not have, keeping the ones it has', () => {
    modes.bundled = [{ name: 'greek_math', lines: [comment, row('alpha', 'α'), row('sum', '∑')] }];
    const mode = modes.data.modes[0];
    modes.addRows(mode, modes.missingRows(mode));
    expect(mode.lines.map((l) => l.text)).toEqual(['# 表', 'alpha\tα', 'sum\t∑']);
    expect(modes.missingRows(mode)).toEqual([]);
    modes.undo();
    expect(modes.dirty).toBe(false);
  });

  it('does not save what the check refuses', async () => {
    api.modesCheck.mockResolvedValue('「greek_math」の 1 行目: 読みと文字を入力してください');
    modes.addRow(modes.data.modes[0]);
    expect(await modes.save()).toBe(false);
    expect(api.modesSave).not.toHaveBeenCalled();
    expect(modes.problem).toContain('1 行目');
  });

  it('keeps unsaved edits and says the files changed outside', async () => {
    modes.removeMode(modes.data.modes[0]);
    api.modesStamp.mockResolvedValue('b');
    await modes.syncOutside();
    expect(modes.external).toBe(true);
    expect(modes.data.modes).toHaveLength(0);
    expect(modes.unsaved()?.stamp).toBe('a');
    await modes.discard();
    expect(modes.data.modes).toHaveLength(1);
    expect(modes.unsaved()).toBeNull();
  });
});
