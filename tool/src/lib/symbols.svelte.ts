import { api, errorText, type SymbolLineText, type SymbolSection, type SymbolTable } from './api';
import { matches } from './filter';
import { reloadImeNotice } from './reloadIme';

export type SymbolLine = SymbolLineText & { key: number };
/** The unsaved edits kept across an update, and the stamp of the file they were made on. A new version reads what an
 * older one saved: keep it readable */
export type SymbolsEdits = { lines: SymbolLineText[]; stamp: string };

const HISTORY = 200;
let nextKey = 0;

const wrap = (text: SymbolLineText): SymbolLine => ({
  ...text,
  items: [...text.items],
  key: nextKey++,
});

const copy = (l: SymbolLine): SymbolLine => ({
  ...l,
  items: [...l.items],
});

const plain = (lines: SymbolLine[]): SymbolLineText[] =>
  lines.map(({ kind, section, text, items, edited }) => ({
    kind,
    section,
    text,
    items: [...items],
    edited,
  }));

const snapshot = (lines: SymbolLine[]) =>
  JSON.stringify(plain(lines).map(({ edited: _edited, ...rest }) => rest));

const textLine = (
  kind: 'blank' | 'comment' | 'heading' | 'section',
  text = '',
  section: SymbolSection | '' = '',
): SymbolLineText => ({
  kind,
  section,
  text,
  items: [],
  edited: false,
});

const memoLine = (l: SymbolLine): string =>
  l.kind === 'comment' ? l.text.replace(/^#\s?/, '') : '';

class SymbolsStore {
  lines = $state<SymbolLine[]>([]);
  private saved = $state('[]');
  path = $state<string | null>(null);
  private stamp = '';
  external = $state(false);
  saving = $state(false);
  disabled = $state(false);
  loaded = $state(false);
  filter = $state('');
  error = $state<string | null>(null);
  notice = $state('');
  problem = $state<string | null>(null);
  closed = $state.raw<Set<SymbolSection>>(new Set());
  /** 使える記号表 */
  tables = $state.raw<SymbolTable[]>([]);

  private checking = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private undoStack: SymbolLine[][] = [];
  private redoStack: SymbolLine[][] = [];
  private lastTag: string | null = null;
  canUndo = $state(false);
  canRedo = $state(false);

  private syncHistory(): void {
    this.canUndo = this.undoStack.length > 0;
    this.canRedo = this.redoStack.length > 0;
  }

  private checkpoint(tag: string | null = null): void {
    this.notice = '';
    if (tag !== null && tag === this.lastTag) return;
    this.lastTag = tag;
    this.undoStack.push(this.lines.map(copy));
    if (this.undoStack.length > HISTORY) this.undoStack.shift();
    this.redoStack = [];
    this.syncHistory();
  }

  private restore(lines: SymbolLine[]): void {
    this.lines = lines;
    this.memoDraft = null;
    this.lastTag = null;
    this.syncHistory();
    this.schedule();
  }

  undo(): void {
    const before = this.undoStack.pop();
    if (!before) return;
    this.redoStack.push(this.lines.map(copy));
    this.restore(before);
  }

  redo(): void {
    const after = this.redoStack.pop();
    if (!after) return;
    this.undoStack.push(this.lines.map(copy));
    this.restore(after);
  }

  dirty = $derived(snapshot(this.lines) !== this.saved);

  headingAt = $derived(this.lines.findIndex((l) => l.kind === 'heading'));
  private firstDataAt = $derived(
    this.lines.findIndex((l) => l.kind === 'section' || l.kind === 'items'),
  );
  private memoEnd = $derived(
    this.headingAt >= 0
      ? this.headingAt
      : this.firstDataAt >= 0
        ? this.firstDataAt
        : this.lines.length,
  );
  hasMemo = $derived(
    this.lines.slice(0, this.memoEnd).every((l) => l.kind === 'blank' || l.kind === 'comment'),
  );
  private memoDraft = $state<string | null>(null);
  get memo(): string {
    if (this.memoDraft !== null) return this.memoDraft;
    return this.hasMemo ? this.lines.slice(0, this.memoEnd).map(memoLine).join('\n') : '';
  }
  set memo(text: string) {
    if (!this.hasMemo) return;
    this.checkpoint('memo');
    this.memoDraft = text;
    const rows = text.split('\n');
    while (rows.length > 0 && rows[rows.length - 1].trim() === '') rows.pop();
    const lines = rows.map((row) =>
      wrap(row.trim() === '' ? textLine('blank') : textLine('comment', `# ${row}`)),
    );
    if (lines.length > 0) lines.push(wrap(textLine('blank')));
    this.lines = [...lines, ...this.lines.slice(this.memoEnd)];
    this.schedule();
  }

  rowsOf(section: SymbolSection): SymbolLine[] {
    const all = this.lines.filter((l) => l.kind === 'items' && l.section === section);
    if (this.filter.trim() === '') return all;
    return all.filter((l) => matches(this.filter, l.items));
  }

  countOf(section: SymbolSection): number {
    return this.lines.filter((l) => l.kind === 'items' && l.section === section).length;
  }

  toggle(section: SymbolSection): void {
    const next = new Set(this.closed);
    if (!next.delete(section)) next.add(section);
    this.closed = next;
  }

  async select(name: string): Promise<boolean> {
    this.saving = true;
    try {
      await api.symbolsSelect(name);
      await this.load();
      this.notice = await reloadImeNotice('表を切り替えました');
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  /** The next opening of the page keeps the edits: brought back after an update, or not written over a changed file */
  private keptForOpen = false;

  keepOnOpen(): void {
    this.keptForOpen = true;
  }

  /** When the page opens: reads the file. While the edits are kept for it, only looks for changes made outside */
  async open(): Promise<void> {
    const keep = this.keptForOpen && this.dirty;
    this.keptForOpen = false;
    await (keep ? this.syncOutside() : this.load());
  }

  unsaved(): SymbolsEdits | null {
    return this.dirty ? { lines: plain(this.lines), stamp: this.stamp } : null;
  }

  /** After an update: reads the file as it is now and puts the kept edits back, still unsaved. A file that has changed
   * since the edits were made is asked about before saving */
  async restoreEdits(edits: SymbolsEdits): Promise<void> {
    await this.load();
    this.lines = edits.lines.map(wrap);
    this.external = edits.stamp !== this.stamp;
    this.stamp = edits.stamp;
    this.keepOnOpen();
    await this.check();
  }

  async load(): Promise<void> {
    try {
      this.tables = await api.symbolsTables();
      const file = await api.symbolsLoad();
      this.disabled = file === null;
      this.path = file?.path ?? null;
      this.stamp = file?.stamp ?? '';
      this.external = false;
      this.lines = (file?.lines ?? []).map(wrap);
      this.saved = snapshot(this.lines);
      this.undoStack = [];
      this.redoStack = [];
      this.lastTag = null;
      this.syncHistory();
      this.error = null;
      this.notice = '';
      this.problem = null;
      this.memoDraft = null;
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  async changedOutside(): Promise<boolean> {
    try {
      const now = await api.symbolsStamp();
      return now !== null && now !== this.stamp;
    } catch {
      return false;
    }
  }

  async syncOutside(): Promise<void> {
    if (this.disabled || !this.loaded || this.saving || !(await this.changedOutside())) return;
    if (this.dirty) {
      this.external = true;
      return;
    }
    await this.load();
    this.notice = '外で変更されたファイルを読み込みました。';
  }

  setItem(line: SymbolLine, index: number, value: string): void {
    this.checkpoint(`item:${line.key}:${index}`);
    line.items[index] = value;
    line.edited = true;
    this.schedule();
  }

  addItem(line: SymbolLine): number {
    this.checkpoint();
    line.items.push('');
    line.edited = true;
    this.schedule();
    return line.items.length - 1;
  }

  removeItem(line: SymbolLine, index: number): void {
    this.checkpoint();
    line.items.splice(index, 1);
    line.edited = true;
    if (line.items.length === 0) {
      const at = this.lines.indexOf(line);
      if (at >= 0) this.lines.splice(at, 1);
    }
    this.schedule();
  }

  addRow(section: SymbolSection): SymbolLine {
    this.checkpoint();
    this.filter = '';
    const next = new Set(this.closed);
    next.delete(section);
    this.closed = next;

    // 同じセクションの最後の行（またはセクション見出し）の後ろへ差し込む
    let insertAt = -1;
    for (let i = 0; i < this.lines.length; i++) {
      const l = this.lines[i];
      if ((l.kind === 'section' || l.kind === 'items') && l.section === section) {
        insertAt = i + 1;
      }
    }
    if (insertAt < 0) {
      if (this.headingAt < 0) {
        this.lines.push(wrap(textLine('heading', '[symbols]')));
      }
      this.lines.push(wrap(textLine('section', `[[${section}]]`, section)));
      insertAt = this.lines.length;
    }
    const items = section === 'autocursor' ? ['（c）'] : ['', ''];
    const added = wrap({
      kind: 'items',
      section,
      text: '',
      items,
      edited: true,
    });
    this.lines.splice(insertAt, 0, added);
    this.schedule();
    return added;
  }

  removeRow(line: SymbolLine): void {
    this.checkpoint();
    const at = this.lines.indexOf(line);
    if (at >= 0) this.lines.splice(at, 1);
    this.schedule();
  }

  async resetToDefault(): Promise<void> {
    try {
      const defaults = await api.symbolsDefault();
      this.checkpoint();
      this.filter = '';
      this.memoDraft = null;
      this.lines = defaults.map((l) => ({ ...wrap(l), edited: l.kind === 'items' }));
      await this.check();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  schedule(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check(), 120);
  }

  async check(): Promise<boolean> {
    const id = ++this.checking;
    try {
      const problem = await api.symbolsCheck(plain(this.lines));
      if (id !== this.checking) return problem === null;
      this.problem = problem;
      this.error = null;
      return problem === null;
    } catch (e) {
      if (id === this.checking) this.error = errorText(e);
      return false;
    }
  }

  async enable(): Promise<boolean> {
    this.saving = true;
    try {
      await api.symbolsEnable();
      await this.load();
      this.notice = await reloadImeNotice('記号入力を有効にしました');
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  async save(): Promise<boolean> {
    clearTimeout(this.timer);
    if (!(await this.check())) return false;
    this.saving = true;
    try {
      await api.symbolsSave(plain(this.lines));
      this.saved = snapshot(this.lines);
      this.external = false;
      this.stamp = (await api.symbolsStamp()) ?? this.stamp;
      this.undoStack = [];
      this.redoStack = [];
      this.lastTag = null;
      this.syncHistory();
      this.notice = await reloadImeNotice('保存しました');
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  async discard(): Promise<void> {
    clearTimeout(this.timer);
    await this.load();
  }
}

export const symbols = new SymbolsStore();
