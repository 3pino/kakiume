import { api, errorText, type BundledTable, type CaseRule, type ModeItem, type ModeLine, type ModesData } from './api';

export type EditLine = ModeLine & { key: number };
export type EditMode = Omit<ModeItem, 'lines' | 'files'> & {
  key: number;
  files: { key: number; path: string }[] | null;
  lines: EditLine[];
};
type State = { autoCommit: boolean; case: CaseRule; modes: EditMode[] };
/** The unsaved edits kept across an update, and the stamp of the files they were made on. A new version reads what an
 * older one saved: keep it readable */
export type ModesEdits = { data: ModesData; stamp: string };

export const CASE_LABELS: Record<CaseRule, string> = {
  exact: '区別する',
  upper: '大文字のみ絞り込み',
  ignore: '区別しない',
};

const HISTORY = 200;
let nextKey = 0;

const wrapMode = (mode: ModeItem): EditMode => ({
  ...mode,
  key: nextKey++,
  files: mode.files?.map((path) => ({ key: nextKey++, path })) ?? null,
  lines: mode.lines.map((line) => ({ ...line, key: nextKey++ })),
});
const wrap = (data: ModesData): State => ({
  autoCommit: data.autoCommit,
  case: data.case,
  modes: data.modes.map(wrapMode),
});
const plain = (state: State): ModesData => ({
  autoCommit: state.autoCommit,
  case: state.case,
  modes: state.modes.map((mode) => ({
    name: mode.name,
    autoCommit: mode.autoCommit,
    case: mode.case,
    files: mode.files?.map((file) => file.path) ?? null,
    lines: mode.lines.map(({ kind, text, reading, surface, edited }) => ({ kind, text, reading, surface, edited })),
  })),
});
// The order of the modes does not matter: the settings keep them by name
const snapshot = (data: ModesData) =>
  JSON.stringify({
    ...data,
    modes: [...data.modes]
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((mode) => ({ ...mode, lines: mode.lines.map(({ edited: _edited, ...rest }) => rest) })),
  });
const empty = (): State => ({ autoCommit: false, case: 'exact', modes: [] });

class ModesStore {
  data = $state<State>(empty());
  private saved = $state(snapshot(plain(empty())));
  private stamp = '';
  external = $state(false);
  saving = $state(false);
  loaded = $state(false);
  error = $state<string | null>(null);
  notice = $state('');
  problem = $state<string | null>(null);
  /** 開いているモード（名前） */
  opened = $state.raw<Set<string>>(new Set());
  bundled = $state.raw<BundledTable[]>([]);
  /** モードに指定できる辞書と表 */
  files = $state.raw<string[]>([]);

  private checking = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private undoStack: State[] = [];
  private redoStack: State[] = [];
  private lastTag: string | null = null;
  canUndo = $state(false);
  canRedo = $state(false);

  dirty = $derived(this.loaded && snapshot(plain(this.data)) !== this.saved);

  private copy(): State {
    return $state.snapshot(this.data) as State;
  }

  private syncHistory(): void {
    this.canUndo = this.undoStack.length > 0;
    this.canRedo = this.redoStack.length > 0;
  }

  private checkpoint(tag: string | null = null): void {
    this.notice = '';
    if (tag !== null && tag === this.lastTag) return;
    this.lastTag = tag;
    this.undoStack.push(this.copy());
    if (this.undoStack.length > HISTORY) this.undoStack.shift();
    this.redoStack = [];
    this.syncHistory();
  }

  private restore(data: State): void {
    this.data = data;
    this.lastTag = null;
    this.syncHistory();
    this.schedule();
  }

  undo(): void {
    const before = this.undoStack.pop();
    if (!before) return;
    this.redoStack.push(this.copy());
    this.restore(before);
  }

  redo(): void {
    const after = this.redoStack.pop();
    if (!after) return;
    this.undoStack.push(this.copy());
    this.restore(after);
  }

  toggle(name: string): void {
    const next = new Set(this.opened);
    if (!next.delete(name)) next.add(name);
    this.opened = next;
  }

  private open_(name: string): void {
    this.opened = new Set(this.opened).add(name);
  }

  /** The next opening of the page keeps the edits: brought back after an update, or not written over changed files */
  private keptForOpen = false;

  keepOnOpen(): void {
    this.keptForOpen = true;
  }

  /** When the page opens: reads the files. While the edits are kept for it, only looks for changes made outside */
  async open(): Promise<void> {
    const keep = this.keptForOpen && this.dirty;
    this.keptForOpen = false;
    await (keep ? this.syncOutside() : this.load());
  }

  unsaved(): ModesEdits | null {
    return this.dirty ? { data: plain(this.data), stamp: this.stamp } : null;
  }

  async restoreEdits(edits: ModesEdits): Promise<void> {
    await this.load();
    this.data = wrap(edits.data);
    this.external = edits.stamp !== this.stamp;
    this.stamp = edits.stamp;
    this.keepOnOpen();
    await this.check();
  }

  async load(): Promise<void> {
    try {
      if (this.bundled.length === 0) this.bundled = await api.modesBundled();
      this.files = await api.modesFiles();
      const page = await api.modesLoad();
      this.stamp = page.stamp;
      this.external = false;
      this.data = wrap(page.data);
      this.saved = snapshot(page.data);
      this.undoStack = [];
      this.redoStack = [];
      this.lastTag = null;
      this.syncHistory();
      this.error = null;
      this.notice = '';
      this.problem = null;
      this.loaded = true;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  async changedOutside(): Promise<boolean> {
    try {
      const now = await api.modesStamp();
      return now !== null && now !== this.stamp;
    } catch {
      return false;
    }
  }

  async syncOutside(): Promise<void> {
    if (!this.loaded || this.saving || !(await this.changedOutside())) return;
    if (this.dirty) {
      this.external = true;
      return;
    }
    await this.load();
    this.notice = '外で変更されたファイルを読み込みました。';
  }

  setDefaults(change: { autoCommit?: boolean; case?: CaseRule }): void {
    this.checkpoint();
    Object.assign(this.data, change);
    this.schedule();
  }

  setOptions(mode: EditMode, change: { autoCommit?: boolean | null; case?: CaseRule | null }): void {
    this.checkpoint();
    Object.assign(mode, change);
    this.schedule();
  }

  /** `name` のモードを足す。`bundled` は付属の表の名前、`dictionary` は辞書を指定するモード */
  addMode(name: string, kind: 'table' | 'dictionary', bundled?: BundledTable): void {
    this.checkpoint();
    const lines = bundled?.lines ?? [];
    this.data.modes.push(
      wrapMode({
        name,
        autoCommit: null,
        case: null,
        files: kind === 'dictionary' ? [] : null,
        lines: lines.map((line) => ({ ...line })),
      }),
    );
    this.open_(name);
    this.schedule();
  }

  removeMode(mode: EditMode): void {
    this.checkpoint();
    const at = this.data.modes.indexOf(mode);
    if (at >= 0) this.data.modes.splice(at, 1);
    this.schedule();
  }

  addRow(mode: EditMode): EditLine {
    this.checkpoint();
    mode.lines.push({ key: nextKey++, kind: 'row', text: '', reading: '', surface: '', edited: true });
    this.schedule();
    return mode.lines[mode.lines.length - 1];
  }

  /** 付属の表にあって、このモードの表に無い行 */
  missingRows(mode: EditMode): ModeLine[] {
    const table = mode.files ? undefined : this.bundled.find((t) => t.name === mode.name);
    if (!table) return [];
    const key = (line: ModeLine) => `${line.reading}\t${line.surface}`;
    const have = new Set(mode.lines.filter((line) => line.kind === 'row').map(key));
    return table.lines.filter((line) => line.kind === 'row' && !have.has(key(line)));
  }

  /** 付属の表の行を足す。今の行は変えない */
  addRows(mode: EditMode, lines: ModeLine[]): void {
    this.checkpoint();
    mode.lines.push(...lines.map((line) => ({ ...line, key: nextKey++ })));
    this.schedule();
  }

  setRow(line: EditLine, change: { reading?: string; surface?: string }): void {
    this.checkpoint(`row:${line.key}:${Object.keys(change).join()}`);
    Object.assign(line, change);
    line.edited = true;
    this.schedule();
  }

  removeRow(mode: EditMode, line: EditLine): void {
    this.checkpoint();
    const at = mode.lines.indexOf(line);
    if (at >= 0) mode.lines.splice(at, 1);
    this.schedule();
  }

  addFile(mode: EditMode, path: string): void {
    this.checkpoint();
    mode.files?.push({ key: nextKey++, path });
    this.schedule();
  }

  setFile(mode: EditMode, key: number, path: string): void {
    this.checkpoint(`file:${key}`);
    const file = mode.files?.find((f) => f.key === key);
    if (file) file.path = path;
    this.schedule();
  }

  removeFile(mode: EditMode, key: number): void {
    this.checkpoint();
    if (mode.files) mode.files = mode.files.filter((f) => f.key !== key);
    this.schedule();
  }

  schedule(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check(), 120);
  }

  async check(): Promise<boolean> {
    const id = ++this.checking;
    try {
      const problem = await api.modesCheck(plain(this.data));
      if (id !== this.checking) return problem === null;
      this.problem = problem;
      this.error = null;
      return problem === null;
    } catch (e) {
      if (id === this.checking) this.error = errorText(e);
      return false;
    }
  }

  async save(): Promise<boolean> {
    clearTimeout(this.timer);
    if (!(await this.check())) return false;
    this.saving = true;
    try {
      const data = plain(this.data);
      await api.modesSave(data);
      this.external = false;
      // 保存した内容を読み直す（書いた行は、そのままの行になる）
      await this.load();
      // モードの表と設定は、次にモードに入るときから使う（IME の再起動は要らない）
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

export const modes = new ModesStore();
