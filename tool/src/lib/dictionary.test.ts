import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Word } from './api';

const api = vi.hoisted(() => ({
  dictionaryLoad: vi.fn(),
  dictionaryCheck: vi.fn(),
  dictionarySave: vi.fn(),
}));
vi.mock('./api', () => ({ api, errorText: (e: unknown) => String(e) }));

const word = (surface: string, comment = ''): Word => ({ reading: `よみ${surface}`, surface, pos: '名詞', comment });

/** What the file says: `complete` false for one which is empty, broken or half written */
const file = (words: Word[], complete = true, skipped = 0) =>
  api.dictionaryLoad.mockImplementation(async () => ({ words: words.map((w) => ({ ...w })), skipped, complete }));

const saved = () => (api.dictionarySave.mock.lastCall?.[0] as Word[]).map((w) => `${w.surface}${w.comment}`);

describe('saving a table whose file changed meanwhile', () => {
  beforeEach(() => {
    vi.resetModules();
    api.dictionaryCheck.mockResolvedValue([]);
    api.dictionarySave.mockReset().mockResolvedValue(undefined);
  });

  const open = async (words: Word[]) => {
    file(words);
    const { dictionary } = await import('./dictionary.svelte');
    await dictionary.load();
    return dictionary;
  };

  it('does not bring back a word removed on another device, and keeps what was changed here', async () => {
    const dictionary = await open([word('a'), word('b'), word('c'), word('d')]);
    dictionary.rows[0].word.comment = 'here';
    dictionary.remove(dictionary.rows[2].key);
    // Pinohub Sync brings the file without "b", with "d" changed and "e" added
    file([word('a'), word('c'), word('d', 'there'), word('e')]);
    expect(await dictionary.save()).toBe(true);
    expect(saved()).toEqual(['ahere', 'dthere', 'e']);
    expect(dictionary.dirty).toBe(false);
  });

  it('keeps a word edited here which was removed there', async () => {
    const dictionary = await open([word('a'), word('b')]);
    dictionary.rows[1].word.comment = 'here';
    file([word('a')]);
    expect(await dictionary.save()).toBe(true);
    expect(saved()).toEqual(['a', 'bhere']);
  });

  it.each([
    ['empty or broken', false, 0],
    ['with a line which cannot be read any more', true, 1],
  ])('takes no word out because of a file %s', async (_, complete, skipped) => {
    const dictionary = await open([word('a'), word('b')]);
    dictionary.rows[0].word.comment = 'here';
    file([], complete, skipped);
    expect(await dictionary.save()).toBe(true);
    expect(saved()).toEqual(['ahere', 'b']);
  });

  it('follows the file also when the save fails first', async () => {
    const dictionary = await open([word('a'), word('b')]);
    dictionary.rows[0].word.comment = 'here';
    file([word('a'), word('c')]);
    api.dictionarySave.mockRejectedValueOnce('full');
    expect(await dictionary.save()).toBe(false);
    expect(dictionary.rows.map((r) => r.word.surface)).toEqual(['a', 'c']);
    expect(await dictionary.save()).toBe(true);
    expect(saved()).toEqual(['ahere', 'c']);
  });

  it('does not bring back a word removed there while an update was applied', async () => {
    const before = await open([word('a'), word('b')]);
    before.rows[0].word.comment = 'here';
    const edits = JSON.parse(JSON.stringify(before.unsaved()));
    vi.resetModules();
    file([word('a'), word('c')]);
    const { dictionary } = await import('./dictionary.svelte');
    await dictionary.restoreEdits(edits);
    expect(await dictionary.save()).toBe(true);
    expect(saved()).toEqual(['ahere', 'c']);
  });
});
