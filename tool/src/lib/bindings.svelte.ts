import { api, errorText, type BindingContext, type BindingLineText, type BindingTable, type KeyName } from './api';
import { bindingTexts, isRow, NO_KEY, settleStandard, standardApplies } from './bindings';
import { matches } from './filter';

export type BindingLine = BindingLineText & { key: number };
/** The unsaved edits kept across an update, and the stamp of the file they were made on. A new version reads what an
 * older one saved: keep it readable */
export type BindingsEdits = { lines: BindingLineText[]; stamp: string };

const HISTORY = 200;
let nextKey = 0;

const wrap = (text: BindingLineText): BindingLine => ({ ...text, key: nextKey++ });
const copy = (l: BindingLine): BindingLine => ({ ...l });
const plain = (lines: BindingLine[]): BindingLineText[] =>
  lines.map(({ kind, text, context, keys, command, edited }) => ({ kind, text, context, keys, command, edited }));
// The standard keys are not part of the file
const written = (lines: BindingLine[]) => lines.filter((l) => l.kind !== 'standard');
const snapshot = (lines: BindingLine[]) =>
  JSON.stringify(plain(written(lines)).map(({ edited: _edited, ...rest }) => rest));
// The user's line from now on: written back from its items
const own = (line: BindingLine) => {
  line.kind = 'binding';
  line.edited = true;
};

class BindingsStore {
  lines = $state<BindingLine[]>([]);
  private saved = $state('[]');
  path = $state<string | null>(null);
  private stamp = '';
  external = $state(false);
  saving = $state(false);
  /** settings.jsonc に bindings がない（標準の割り当てを使っている） */
  disabled = $state(false);
  loaded = $state(false);
  filter = $state('');
  error = $state<string | null>(null);
  notice = $state('');
  problem = $state<string | null>(null);
  closed = $state.raw<Set<BindingContext>>(new Set());
  /** 使える割り当てのファイル */
  tables = $state.raw<BindingTable[]>([]);
  /** コマンドの名前（ドキュメントの順） */
  commands = $state.raw<string[]>([]);
  /** キーの名前（キーを押して入力するダイアログに渡す） */
  names = $state.raw<KeyName[]>([]);

  /** ファイルに書かなくても効く番号キー */
  private standard: BindingLineText[] = [];

  private checking = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private undoStack: BindingLine[][] = [];
  private redoStack: BindingLine[][] = [];
  private lastTag: string | null = null;
  canUndo = $state(false);
  canRedo = $state(false);

  dirty = $derived(snapshot(this.lines) !== this.saved);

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

  private restore(lines: BindingLine[]): void {
    this.lines = lines;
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

  private settle(): void {
    settleStandard(this.lines, this.standard, this.commands, wrap);
  }

  rowsOf(context: BindingContext): BindingLine[] {
    const all = this.lines.filter((l) => isRow(l) && l.context === context);
    if (this.filter.trim() === '') return all;
    return all.filter((l) => matches(this.filter, bindingTexts(l.keys, l.command)));
  }

  countOf(context: BindingContext): number {
    return this.lines.filter((l) => isRow(l) && l.context === context).length;
  }

  toggle(context: BindingContext): void {
    const next = new Set(this.closed);
    if (!next.delete(context)) next.add(context);
    this.closed = next;
  }

  async select(name: string): Promise<boolean> {
    this.saving = true;
    try {
      await api.bindingsSelect(name);
      await this.load();
      this.notice = 'ファイルを切り替えました';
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

  unsaved(): BindingsEdits | null {
    return this.dirty ? { lines: plain(written(this.lines)), stamp: this.stamp } : null;
  }

  /** After an update: reads the file as it is now and puts the kept edits back, still unsaved. A file that has changed
   * since the edits were made is asked about before saving */
  async restoreEdits(edits: BindingsEdits): Promise<void> {
    await this.load();
    this.lines = edits.lines.map(wrap);
    this.settle();
    this.external = edits.stamp !== this.stamp;
    this.stamp = edits.stamp;
    this.keepOnOpen();
    await this.check();
  }

  async load(): Promise<void> {
    try {
      // Modes are added on their own page, so the commands are read each time
      this.commands = (await api.bindingsCommands()).map((c) => c.name);
      if (this.names.length === 0) this.names = await api.romajiKeyNames();
      if (this.standard.length === 0) this.standard = await api.bindingsStandard();
      this.tables = await api.bindingsTables();
      const file = await api.bindingsLoad();
      this.disabled = file === null;
      this.path = file?.path ?? null;
      this.stamp = file?.stamp ?? '';
      this.external = false;
      // ファイルを使っていないあいだは、標準の割り当てを見せる（編集はできない）
      this.lines = (file?.lines ?? (await api.bindingsDefault())).map(wrap);
      this.settle();
      this.saved = snapshot(this.lines);
      this.undoStack = [];
      this.redoStack = [];
      this.lastTag = null;
      this.syncHistory();
      this.error = null;
      this.notice = '';
      this.problem = null;
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  async changedOutside(): Promise<boolean> {
    try {
      const now = await api.bindingsStamp();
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

  setKeys(line: BindingLine, value: string): void {
    const keys = value.replace(/\s+/g, '');
    if (keys === line.keys) return;
    this.checkpoint(`keys:${line.key}`);
    line.keys = keys;
    own(line);
    this.settle();
    this.schedule();
  }

  setCommand(line: BindingLine, value: string): void {
    this.checkpoint(`command:${line.key}`);
    // その番目にキーを足すときは、出ている標準のキーも残す（残すには書く）
    const standard = this.lines.find((l) => l !== line && l.kind === 'standard' && l.command === value);
    if (standard && line.context === 'conversion') own(standard);
    line.command = value;
    own(line);
    this.settle();
    this.schedule();
  }

  addRow(context: BindingContext): BindingLine {
    this.checkpoint();
    this.filter = '';
    const next = new Set(this.closed);
    next.delete(context);
    this.closed = next;
    // 同じ context の最後の割り当ての後ろへ。まだなければ、ファイルの末尾へ（前に空行を 1 つ）
    let insertAt = -1;
    this.lines.forEach((l, i) => {
      if (isRow(l) && l.context === context) insertAt = i + 1;
    });
    if (insertAt < 0) {
      if (this.lines.length > 0 && this.lines[this.lines.length - 1].kind !== 'blank') {
        this.lines.push(wrap({ kind: 'blank', text: '', context: '', keys: '', command: '', edited: false }));
      }
      insertAt = this.lines.length;
    }
    const added = wrap({ kind: 'binding', text: '', context, keys: '', command: 'convert', edited: true });
    this.lines.splice(insertAt, 0, added);
    this.schedule();
    // 配列に入れたあとの値（変えると画面に伝わる）を返す
    return this.lines[insertAt];
  }

  removeRow(line: BindingLine): void {
    this.checkpoint();
    const at = this.lines.indexOf(line);
    if (at < 0) return;
    const standard = line.context === 'conversion' ? this.standard.find((s) => s.command === line.command) : undefined;
    const { command, kind } = line;
    this.lines.splice(at, 1);
    // その番目にキーがなくなるとき、標準のキーが戻らないように書く
    if (standard && (kind === 'standard' || standardApplies(this.lines, standard, this.commands))) {
      const none = { kind: 'binding', text: '', context: 'conversion', keys: NO_KEY, command, edited: true } as const;
      this.lines.splice(at, 0, wrap(none));
    }
    this.settle();
    this.schedule();
  }

  async resetToDefault(): Promise<void> {
    try {
      const defaults = await api.bindingsDefault();
      this.checkpoint();
      this.filter = '';
      this.lines = defaults.map((l) => ({ ...wrap(l), edited: l.kind === 'binding' }));
      this.settle();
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
    if (this.disabled) return true;
    const id = ++this.checking;
    try {
      const problem = await api.bindingsCheck(plain(this.lines));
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
      await api.bindingsEnable();
      await this.load();
      this.notice = 'bindings.tsv を使うようにしました';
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
      await api.bindingsSave(plain(this.lines));
      this.saved = snapshot(this.lines);
      this.external = false;
      this.stamp = (await api.bindingsStamp()) ?? this.stamp;
      this.undoStack = [];
      this.redoStack = [];
      this.lastTag = null;
      this.syncHistory();
      this.notice = '保存しました';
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

export const bindings = new BindingsStore();
