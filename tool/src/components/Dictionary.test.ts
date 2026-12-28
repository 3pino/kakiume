// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { mount, tick, unmount } from 'svelte';
import Dictionary from './Dictionary.svelte';
import { dictionary } from '../lib/dictionary.svelte';
import { api, type Word } from '../lib/api';

vi.mock('../lib/api', () => ({
  api: {
    dictionaryLoad: vi.fn(),
    dictionaryHasPos: async () => true,
    dictionaryCheck: async () => [],
  },
  errorText: String,
}));
vi.mock('../lib/start.svelte', () => ({ posLabels: () => ['名詞', '人名'] }));

const word: Word = { reading: 'ねこ', surface: '猫', pos: '名詞', comment: '' };
let instance: ReturnType<typeof mount> | undefined;

async function render(words: Word[] = [word, word]) {
  dictionary.filter = '';
  dictionary.loaded = false;
  vi.mocked(api.dictionaryLoad).mockResolvedValue({ words: words.map((w) => ({ ...w })), skipped: 0, complete: true });
  instance = mount(Dictionary, { target: document.body });
  // The singleton can still contain rows from the previous test until onMount loads the fixture.
  await vi.waitFor(() => expect(dictionary.loaded).toBe(true));
  await tick();
}

beforeEach(() => {
  // jsdom has no layout or resize notifications; the list still reads clientHeight.
  vi.stubGlobal('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  });
});

afterEach(async () => {
  if (instance) await unmount(instance);
  instance = undefined;
  document.body.innerHTML = '';
  vi.unstubAllGlobals();
});

function rows() {
  return Array.from(document.querySelectorAll('.table-row'));
}

function fields(row = rows()[0]) {
  return Array.from(row.querySelectorAll('input'));
}

function press(target: HTMLElement, key: string, options?: KeyboardEventInit) {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...options });
  target.dispatchEvent(event);
  return event.defaultPrevented;
}

it('moves between text cells at the matching edge and sets the caret', async () => {
  await render();
  const [reading, surface] = fields();
  reading.focus();
  reading.setSelectionRange(1, 1);
  expect(press(reading, 'ArrowRight')).toBe(false);
  expect(press(reading, 'ArrowLeft')).toBe(false);
  reading.setSelectionRange(reading.value.length, reading.value.length);
  expect(press(reading, 'ArrowRight')).toBe(true);
  expect(document.activeElement).toBe(surface);
  expect([surface.selectionStart, surface.selectionEnd]).toEqual([0, 0]);
  expect(press(surface, 'ArrowLeft')).toBe(true);
  expect(document.activeElement).toBe(reading);
  expect([reading.selectionStart, reading.selectionEnd]).toEqual([reading.value.length, reading.value.length]);
});

it('keeps the row boundaries and leaves arrows in the POS selector to the browser', async () => {
  await render();
  const [, surface, comment] = fields();
  const [reading] = fields(rows()[1]);
  const pos = rows()[0].querySelector('select')!;
  reading.focus();
  reading.setSelectionRange(0, 0);
  expect(press(reading, 'ArrowLeft')).toBe(false);
  expect(document.activeElement).toBe(reading);
  comment.focus();
  expect(press(comment, 'ArrowRight')).toBe(false);
  expect(document.activeElement).toBe(comment);
  expect(press(comment, 'ArrowLeft')).toBe(true);
  expect(document.activeElement).toBe(pos);
  surface.focus();
  surface.setSelectionRange(surface.value.length, surface.value.length);
  expect(press(surface, 'ArrowRight')).toBe(true);
  expect(document.activeElement).toBe(pos);
  for (const key of ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Enter']) {
    expect(press(pos, key)).toBe(false);
  }
  const lastPos = rows()[1].querySelector('select')!;
  lastPos.focus();
  expect(press(lastPos, 'ArrowDown')).toBe(false);
  expect(press(lastPos, 'Enter')).toBe(false);
  expect(dictionary.rows).toHaveLength(2);
});

it('does not change cells for selections, modifiers, composition, or a key already handled by the input', async () => {
  await render();
  const [reading, surface] = fields();
  reading.focus();
  reading.setSelectionRange(0, reading.value.length);
  expect(press(reading, 'ArrowRight')).toBe(false);
  reading.setSelectionRange(reading.value.length, reading.value.length);
  for (const options of [{ shiftKey: true }, { ctrlKey: true }, { altKey: true }, { metaKey: true }, { isComposing: true }, { keyCode: 229 }]) {
    expect(press(reading, 'ArrowRight', options)).toBe(false);
  }
  expect(document.activeElement).toBe(reading);
  surface.focus();
  surface.setSelectionRange(0, 0);
  surface.addEventListener('keydown', (e) => e.preventDefault(), { once: true });
  press(surface, 'ArrowLeft');
  expect(document.activeElement).toBe(surface);
});

it.each(['Enter', 'ArrowDown'])('adds a row with %s at the bottom and focuses its reading field', async (key) => {
  await render();
  const [, , firstComment] = fields();
  const [, , lastComment] = fields(rows()[1]);
  expect(press(firstComment, key)).toBe(false);
  expect(dictionary.rows).toHaveLength(2);
  lastComment.focus();
  for (const options of [{ isComposing: true }, { keyCode: 229 }, { shiftKey: true }]) {
    expect(press(lastComment, key, options)).toBe(false);
  }
  expect(dictionary.rows).toHaveLength(2);
  expect(press(lastComment, key)).toBe(true);
  expect(dictionary.rows).toHaveLength(3);
  await vi.waitFor(() => expect(rows()).toHaveLength(3));
  const [newReading] = fields(rows()[2]);
  await vi.waitFor(() => expect(document.activeElement).toBe(newReading));
  expect(press(newReading, key)).toBe(true);
  expect(dictionary.rows).toHaveLength(3);
});

it.each(['Enter', 'ArrowDown'])('clears the filter and focuses the new last row with %s on a filtered result', async (key) => {
  await render([word, ...Array.from({ length: 30 }, (_, i) => ({ ...word, reading: 'いぬ', surface: `犬${i}` }))]);
  expect(document.querySelector('.virtual-list')?.clientHeight).toBe(0);
  expect(rows().length).toBeLessThan(dictionary.rows.length);
  dictionary.filter = '猫';
  await tick();
  expect(rows()).toHaveLength(1);
  const [reading] = fields();
  reading.focus();
  expect(press(reading, key)).toBe(true);
  expect(dictionary.filter).toBe('');
  expect(dictionary.rows).toHaveLength(32);
  const added = dictionary.rows.at(-1)!;
  await vi.waitFor(() => {
    const lastRow = rows().at(-1)!;
    expect(lastRow.getAttribute('data-key')).toBe(String(added.key));
    const [newReading] = fields(lastRow);
    expect(document.activeElement).toBe(newReading);
  });
});
