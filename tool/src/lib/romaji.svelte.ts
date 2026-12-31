import { api, errorText, type KeyName, type LineText, type RomajiTable } from './api';
import { matches } from './filter';
import { parseKeys, showToken, unusedKeys } from './keys';
import { addItem, removeItem, setValue, type Field } from './romajiGrid';

/** 表の設定 shiftMode（Shift の扱い。`''` は書いていない） */
export type ShiftMode = '' | 'ignore' | 'fallback' | 'strict';

/** 画面の 1 行。`key` は描画用の印 */
export type Line = LineText & { key: number; confirmed: string[]; readings: string[] };
/** The unsaved edits kept across an update, and the stamp of the file they were made on. A new version reads what an
 * older one saved: keep it readable */
export type RomajiEdits = { lines: LineText[]; stamp: string };

/** 規則のない行（空行・コメント） */
const textLine = (kind: 'blank' | 'comment' | 'setting' | 'section', text = ''): LineText => ({
  kind,
  text,
  keys: [],
  outputs: [],
  pendings: [],
  options: [],
  comment: '',
  edited: false,
});

/**
 * `#` のコメントで始まる、規則のまとまり。コメントの最初の行が見出し、続くコメントの行はその説明。
 * 先頭の見出しの前に規則があるときは、見出しのないまとまり（`title` が null）になる
 */
export type Group = { key: number; title: Line | null; notes: Line[]; items: Line[] };

/** 末尾の規則のまとまりの key */
export const END_GROUP = -2;
/** この行の下は、入力の末尾にあるときだけ使う規則 */
const END_HEADING = '[[final]]';
const startsEnd = (l: LineText): boolean => l.kind === 'section' && l.text === END_HEADING;

let nextKey = 0;
/** 確定文字・読み・出力・次の入力は、キーごとに 1 つ（足りなければ空） */
const line = (text: LineText): Line => {
  const pad = (items: string[] = []) => text.keys.map((_, i) => items[i] ?? '');
  return {
    ...text,
    confirmed: pad(text.confirmed),
    readings: pad(text.readings),
    outputs: pad(text.outputs),
    pendings: pad(text.pendings),
    key: nextKey++,
  };
};
const copy = (l: Line): Line => ({
  ...l,
  keys: [...l.keys],
  confirmed: [...l.confirmed],
  readings: [...l.readings],
  outputs: [...l.outputs],
  pendings: [...l.pendings],
  options: [...l.options],
});
/** 元に戻せる回数の上限 */
const HISTORY = 200;
const plain = (lines: Line[]): LineText[] =>
  lines.map(({ kind, text, keys, confirmed, readings, outputs, pendings, options, comment, inherited, edited }) => ({
    kind,
    text,
    keys: [...keys],
    confirmed: [...confirmed],
    readings: [...readings],
    outputs: [...outputs],
    pendings: [...pendings],
    options: [...options],
    comment,
    ...(inherited ? { inherited: [...inherited] } : {}),
    edited,
  }));
/** 中身の印（`edited` は含めない: 直して元に戻した行は、変えたことにしない） */
const snapshot = (lines: Line[]) => JSON.stringify(plain(lines).map(({ edited: _edited, ...rest }) => rest));

/** 行を、見出しのコメントごとのまとまりに分ける（空行は、まとまりの切れ目になるだけ）。末尾の規則は入れない（`endOf`） */
export function groupsOf(lines: readonly Line[]): Group[] {
  const groups: Group[] = [];
  let current: Group | null = null;
  let afterComment = false;
  let end = false;
  for (const l of lines) {
    if (l.kind === 'section') {
      end = startsEnd(l);
      current = null;
      afterComment = false;
      continue;
    }
    if (end) continue;
    if (l.kind === 'comment') {
      // 続けて書いたコメントは、見出しの説明（見出しの次の行から、規則が出るまで）
      if (afterComment && current && current.title && current.items.length === 0) current.notes.push(l);
      else {
        current = { key: l.key, title: l, notes: [], items: [] };
        groups.push(current);
      }
      afterComment = true;
      continue;
    }
    afterComment = false;
    if (l.kind !== 'rules') continue;
    if (!current) {
      // 先頭のまとまりは -1。`[[romaji]]` のすぐ下にも、見出しのないまとまりができる
      current = { key: groups.length === 0 ? -1 : -(l.key + 10), title: null, notes: [], items: [] };
      groups.push(current);
    }
    current.items.push(l);
  }
  return groups;
}

/** 末尾の規則（`[[final]]` の下）。1 つのまとまりで見せ、コメントは説明にする */
export function endOf(lines: readonly Line[]): Group {
  const group: Group = { key: END_GROUP, title: null, notes: [], items: [] };
  let end = false;
  for (const l of lines) {
    if (l.kind === 'section') end = startsEnd(l);
    else if (end && l.kind === 'comment') group.notes.push(l);
    else if (end && l.kind === 'rules') group.items.push(l);
  }
  return group;
}

/** 1 行の中の、打っても使われないキー列（`by` が先に決まる） */
export type Unused = { by: string; keys: string[] };

/** 打っても使われないキー列がある行（行の `key` ごと） */
export function unusedOf(lines: readonly Line[]): Map<number, Unused[]> {
  const rules: string[] = [];
  const keys: string[] = [];
  let end = false;
  for (const l of lines) {
    if (l.kind === 'section') end = startsEnd(l);
    if (l.kind !== 'rules') continue;
    keys.push(...l.keys);
    if (!end) rules.push(...l.keys);
  }
  const unused = unusedKeys(rules, keys);
  const out = new Map<number, Unused[]>();
  for (const l of lines) {
    if (l.kind !== 'rules') continue;
    const found: Unused[] = [];
    for (const key of l.keys) {
      const by = unused.get(key);
      if (by === undefined) continue;
      const same = found.find((other) => other.by === by);
      if (same) same.keys.push(key);
      else found.push({ by, keys: [key] });
    }
    if (found.length > 0) out.set(l.key, found);
  }
  return out;
}

/** メモ（`[romaji]` より上）の 1 行の文字: `# ` を除く */
const memoLine = (l: Line): string => (l.kind === 'comment' ? l.text.replace(/^#\s?/, '') : '');

/** コメントの行の見出しの文字（先頭の `#` と空白を除く） */
export const titleOf = (l: Line): string => l.text.replace(/^#+\s*/, '');


/** 文字変換表（romaji.tsv）の編集中の行。保存するまでファイルには書かない */
class RomajiStore {
  lines = $state<Line[]>([]);
  private saved = $state('[]');
  path = $state<string | null>(null);
  /** 読み込んだときのファイルの更新の印 */
  private stamp = '';
  /** 編集中に、ファイルが外で変わった（読み直すと編集中の変更が消えるので、表示のみ） */
  external = $state(false);
  /** 保存している間 */
  saving = $state(false);
  /** settings.jsonc に romaji の指定がない */
  disabled = $state(false);
  loaded = $state(false);
  filter = $state('');
  error = $state<string | null>(null);
  notice = $state('');
  /** 保存できない理由（ファイルを読むときと同じ検査） */
  problem = $state<string | null>(null);
  /** 閉じているまとまり（見出しの行の key。見出しのないまとまりは -1） */
  closed = $state.raw<Set<number>>(new Set());
  /** キーの名前と、それが表す文字 */
  names = $state.raw<KeyName[]>([]);
  private checking = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  // 元に戻す・やり直す: 変更前の行のコピー。同じ `tag` の続けての変更（見出しの入力中など）は 1 回にまとめる
  private undoStack: Line[][] = [];
  private redoStack: Line[][] = [];
  private lastTag: string | null = null;
  canUndo = $state(false);
  canRedo = $state(false);

  private syncHistory(): void {
    this.canUndo = this.undoStack.length > 0;
    this.canRedo = this.redoStack.length > 0;
  }

  /** これから行を変える。変える前の状態を、元に戻せるように取っておく */
  private checkpoint(tag: string | null = null): void {
    this.notice = '';
    if (tag !== null && tag === this.lastTag) return;
    this.lastTag = tag;
    this.undoStack.push(this.lines.map(copy));
    if (this.undoStack.length > HISTORY) this.undoStack.shift();
    this.redoStack = [];
    this.syncHistory();
  }

  private restore(lines: Line[]): void {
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

  /** 直前の変更を、やり直せない形で取り消す（足したばかりの行・項目に何も入れずにやめたとき） */
  rollback(): void {
    const before = this.undoStack.pop();
    if (before) this.restore(before);
  }

  dirty = $derived(snapshot(this.lines) !== this.saved);

  /** `[romaji]` の行の位置（なければ -1） */
  headingAt = $derived(this.lines.findIndex((l) => l.kind === 'heading'));
  /**
   * `[romaji]` より上はメモ（ファイルの説明）。コメントと空行だけのときだけメモとして扱う
   * （規則があれば、これまでどおりグループの木に出す）
   */
  hasMemo = $derived(this.headingAt >= 0 && this.lines.slice(0, this.headingAt).every((l) => l.kind !== 'rules'));
  /** 入力中のメモ（末尾の空行を消さないため。読み直したら捨てる） */
  private memoDraft = $state<string | null>(null);
  get memo(): string {
    if (this.memoDraft !== null) return this.memoDraft;
    return this.hasMemo ? this.lines.slice(0, this.headingAt).map(memoLine).join('\n') : '';
  }
  /** メモを直した。空でない行は `# ` を付けてコメントにし、`[romaji]` の前に空行を 1 つ置く */
  set memo(text: string) {
    if (!this.hasMemo) return;
    this.checkpoint('memo');
    this.memoDraft = text;
    const rows = text.split('\n');
    while (rows.length > 0 && rows[rows.length - 1].trim() === '') rows.pop();
    const lines = rows.map((row) =>
      line(row.trim() === '' ? textLine('blank') : textLine('comment', `# ${row}`)),
    );
    if (lines.length > 0) lines.push(line(textLine('blank')));
    this.lines = [...lines, ...this.lines.slice(this.headingAt)];
    this.schedule();
  }
  /** 表の設定 shiftMode の値（書いてなければ `''`） */
  get shiftMode(): ShiftMode {
    const found = this.lines.find((l) => l.kind === 'setting');
    const value = found?.text.trim().replace(/^shiftMode\s*=\s*/, '') ?? '';
    return value === 'ignore' || value === 'fallback' || value === 'strict' ? value : '';
  }
  /** shiftMode を変える（`''` で消す）。見出し `[romaji]` がなければ、ファイルの先頭に足す */
  set shiftMode(value: ShiftMode) {
    if (value === this.shiftMode) return;
    this.checkpoint();
    const at = this.lines.findIndex((l) => l.kind === 'setting');
    if (value === '') {
      if (at >= 0) this.lines.splice(at, 1);
    } else if (at >= 0) {
      this.lines[at] = { ...this.lines[at], text: `shiftMode=${value}` };
    } else {
      const added: Line[] = [line(textLine('setting', `shiftMode=${value}`))];
      if (this.headingAt < 0) {
        added.unshift(line({ ...textLine('blank'), kind: 'heading', text: '[romaji]' }));
        this.lines.splice(0, 0, ...added, line(textLine('blank')));
      } else {
        this.lines.splice(this.headingAt + 1, 0, ...added);
      }
    }
    this.schedule();
  }

  /** 見出しのあと（メモがないときは全部）のグループ */
  groups = $derived(groupsOf(this.hasMemo ? this.lines.slice(this.headingAt + 1) : this.lines));
  /** 末尾の規則 */
  end = $derived(endOf(this.lines));

  ruleCount = $derived(this.lines.reduce((n, l) => n + (l.kind === 'rules' ? l.keys.length : 0), 0));

  unused = $derived(unusedOf(this.lines));
  unusedCount = $derived([...this.unused.values()].flat().reduce((n, found) => n + found.keys.length, 0));

  private keySearchTexts(text: string): string[] {
    const out = [text];
    const parsed = parseKeys(text);
    if (!parsed) return out;
    const shown = parsed.tokens.map((t) => showToken(t, this.names));
    out.push(shown.map((token, i) => (i === 0 ? '' : parsed.seps[i - 1]) + token).join(''));
    out.push(...parsed.tokens, ...shown);
    return out;
  }

  /** 絞り込みに合う規則の行 */
  visible(group: Group): Line[] {
    if (this.filter.trim() === '') return group.items;
    return group.items.filter((l) =>
      matches(this.filter, [
        ...l.keys.flatMap((k) => this.keySearchTexts(k)),
        ...l.confirmed,
        ...l.readings,
        ...l.outputs,
        ...l.pendings,
      ]),
    );
  }

  /** 使える文字変換表 */
  tables = $state.raw<RomajiTable[]>([]);

  /**
   * 使う表を切り替える（編集中の変更は捨てるので、呼び出し側が確認してから）。settings.jsonc を書き換え、読み直し、IME に反映させる
   */
  async select(name: string): Promise<boolean> {
    this.saving = true;
    try {
      await api.romajiSelect(name);
      await this.load();
      this.notice = '表を切り替えました';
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

  unsaved(): RomajiEdits | null {
    return this.dirty ? { lines: plain(this.lines), stamp: this.stamp } : null;
  }

  /** After an update: reads the file as it is now and puts the kept edits back, still unsaved. A file that has changed
   * since the edits were made is asked about before saving */
  async restoreEdits(edits: RomajiEdits): Promise<void> {
    await this.load();
    // Edits an earlier version kept have no [[final]]: the part added for the table stays
    const added = this.lines.findIndex((l) => l.inherited !== undefined);
    const rest = added >= 0 && !edits.lines.some(startsEnd) ? this.lines.slice(added) : [];
    this.lines = [...edits.lines.map(line), ...rest];
    this.external = edits.stamp !== this.stamp;
    this.stamp = edits.stamp;
    this.keepOnOpen();
    await this.check();
  }

  async load(): Promise<void> {
    try {
      if (this.names.length === 0) this.names = await api.romajiKeyNames();
      this.tables = await api.romajiTables();
      const file = await api.romajiLoad();
      this.disabled = file === null;
      this.path = file?.path ?? null;
      this.stamp = file?.stamp ?? '';
      this.external = false;
      this.lines = (file?.lines ?? []).map(line);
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

  /** ファイルが、読み込んだあと外で変わっているか */
  async changedOutside(): Promise<boolean> {
    try {
      const now = await api.romajiStamp();
      return now !== null && now !== this.stamp;
    } catch {
      return false;
    }
  }

  /**
   * ウィンドウに戻ったときなどに、外での変更を取り込む。編集中の変更がないときだけ読み直す（あるときは `external` で伝える）
   */
  async syncOutside(): Promise<void> {
    if (this.disabled || !this.loaded || this.saving || !(await this.changedOutside())) return;
    if (this.dirty) {
      this.external = true;
      return;
    }
    await this.load();
    this.notice = '外で変更されたファイルを読み込みました。';
  }

  toggle(key: number): void {
    const next = new Set(this.closed);
    if (!next.delete(key)) next.add(key);
    this.closed = next;
  }

  /** セルを変えた。その行は、保存するときセルから書き直す（よその行はそのまま） */
  touch(l: Line): void {
    l.edited = true;
    this.schedule();
  }

  /** 見出しの文字を変えた */
  setTitle(l: Line, text: string): void {
    this.checkpoint(`title:${l.key}`);
    l.text = text.trim() === '' ? '#' : `# ${text}`;
    this.schedule();
  }

  /** まとまりの最後に、空の規則を足す。足した行を返す */
  addRule(group: Group): Line {
    this.checkpoint();
    this.filter = '';
    const last = group.items.at(-1) ?? group.notes.at(-1) ?? group.title;
    let at = last ? this.lines.indexOf(last) + 1 : this.lines.length;
    if (!last && group.key === END_GROUP) {
      const heading = this.lines.findIndex(startsEnd);
      if (heading >= 0) at = heading + 1;
      else {
        this.lines.push(line({ ...textLine('section', END_HEADING), inherited: [] }));
        at = this.lines.length;
      }
    }
    const added = line({ ...textLine('blank'), kind: 'rules', keys: [''], outputs: [''], pendings: [''], edited: true });
    this.lines.splice(at, 0, added);
    this.schedule();
    return added;
  }

  /** 末尾の規則の前（なければファイルの終わり）に、新しいまとまり（見出しだけ）を足す。見出しの行を返す */
  addGroup(): Line {
    this.checkpoint();
    this.filter = '';
    const heading = this.lines.findIndex(startsEnd);
    const at = heading < 0 ? this.lines.length : heading;
    const title = line(textLine('comment', '# 新しいグループ'));
    const added = [title];
    if (at > 0 && this.lines[at - 1].kind !== 'blank') added.unshift(line(textLine('blank')));
    // ファイルにある [[final]] の前には、空行を置く（足して見せている行は、書くときに置かれる）
    if (heading >= 0 && !this.lines[heading].inherited) added.push(line(textLine('blank')));
    this.lines.splice(at, 0, ...added);
    this.schedule();
    return title;
  }

  /** まとまりを、見出し・説明・規則ごと取り除く（直前の空行も） */
  removeGroup(group: Group): void {
    this.checkpoint();
    const drop = new Set<Line>([...(group.title ? [group.title] : []), ...group.notes, ...group.items]);
    const first = this.lines.findIndex((l) => drop.has(l));
    if (first > 0 && this.lines[first - 1].kind === 'blank') drop.add(this.lines[first - 1]);
    this.lines = this.lines.filter((l) => !drop.has(l));
    this.schedule();
  }

  /**
   * グループ（見出し・説明・規則・続く空行）を、グループの並びの `to` 番目（動かしたあとの位置）に動かす。
   * 見出しのないグループ（先頭）は動かさず、その前にも置かない。グループの間には空行を 1 つ置く
   */
  moveGroup(group: Group, to: number): boolean {
    const groups = this.groups;
    const from = groups.findIndex((g) => g.key === group.key);
    const first = groups[0]?.title === null ? 1 : 0;
    if (from < first || to < first || to >= groups.length || from === to) return false;
    const starts = groups.map((g) => this.lines.indexOf((g.title ?? g.items[0]) as Line));
    if (starts.some((at) => at < 0)) return false;
    // まとまりは、次のまとまりか `[[…]]` の行の手前まで（その行と末尾の規則は動かさない）
    const ends = starts.map((start, i) => {
      const next = starts[i + 1] ?? this.lines.length;
      const section = this.lines.findIndex((l, at) => at > start && l.kind === 'section');
      return section < 0 ? next : Math.min(next, section);
    });
    const spans = starts.map((start, i) => this.lines.slice(start, ends[i]));
    const [moved] = spans.splice(from, 1);
    spans.splice(to, 0, moved);
    this.checkpoint();
    const lines: Line[] = [];
    let done = 0;
    spans.forEach((span, i) => {
      lines.push(...this.lines.slice(done, starts[i]), ...span);
      if (i < spans.length - 1 && span.at(-1)?.kind !== 'blank') lines.push(line(textLine('blank')));
      done = ends[i];
    });
    this.lines = [...lines, ...this.lines.slice(done)];
    this.schedule();
    return true;
  }

  /** 規則の行を、`toGroup` の `to` 番目（取り除いたあとの規則の位置）に動かす */
  moveLine(l: Line, toGroup: Group, to: number): boolean {
    const remaining = toGroup.items.filter((item) => item !== l);
    const clamped = Math.max(0, Math.min(remaining.length, to));
    const currentIndex = toGroup.items.indexOf(l);
    if (currentIndex === clamped) return false;
    if (this.lines.indexOf(l) < 0) return false;
    this.checkpoint();
    this.lines = this.lines.filter((other) => other !== l);
    let insertAt: number;
    if (clamped < remaining.length) {
      insertAt = this.lines.indexOf(remaining[clamped]);
    } else {
      const anchor = remaining.at(-1) ?? toGroup.notes.at(-1) ?? toGroup.title;
      insertAt = anchor ? this.lines.indexOf(anchor) + 1 : this.lines.length;
    }
    if (insertAt < 0) insertAt = this.lines.length;
    this.lines.splice(insertAt, 0, l);
    this.schedule();
    return true;
  }

  /** 行を消す */
  removeLine(l: Line): void {
    this.checkpoint();
    this.lines = this.lines.filter((other) => other !== l);
    this.schedule();
  }

  /** 項目（キーと、対の確定文字・読み・出力・次の入力）を行の最後に足す。足した項目の番号を返す */
  addItem(l: Line): number {
    this.checkpoint();
    addItem(l);
    this.touch(l);
    return l.keys.length - 1;
  }

  /** i 番目の項目を消す。最後の項目なら行ごと消える */
  removeItem(l: Line, index: number): void {
    if (l.keys.length === 1) return this.removeLine(l);
    this.checkpoint();
    removeItem(l, index);
    this.touch(l);
  }

  /** セルの文字を直す（同じなら何もしない。戻り値: 変わったか） */
  setCell(l: Line, field: Field, index: number, text: string): boolean {
    const before = l[field][index];
    const probe = { ...l, [field]: [...l[field]] };
    setValue(probe, field, index, text);
    if (probe[field][index] === before) return false;
    this.checkpoint();
    l[field][index] = probe[field][index];
    this.touch(l);
    return true;
  }

  /** キーのセルを直す（キー入力のダイアログの結果）。`added`: 足したばかりの行・項目のキー（足した操作と、元に戻す 1 回にする） */
  setKey(l: Line, index: number, text: string, added = false): void {
    if (l.keys[index] === text) return;
    if (!added) this.checkpoint();
    l.keys[index] = text;
    this.touch(l);
  }

  private schedule(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check(), 250);
  }

  /** 編集のたびに、保存できるかを確認する（遅れて届いた古い結果は捨てる） */
  async check(): Promise<void> {
    const ticket = ++this.checking;
    try {
      const problem = await api.romajiCheck(plain(this.lines));
      if (ticket === this.checking) this.problem = problem;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** 保存できたか */
  async save(): Promise<boolean> {
    clearTimeout(this.timer);
    await this.check();
    if (this.problem) {
      this.error = this.problem;
      return false;
    }
    this.saving = true;
    try {
      await api.romajiSave(plain(this.lines));
      // 書き直した行を読み込み直す（グループは展開されている）
      await this.load();
      this.notice = '保存しました';
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.saving = false;
    }
  }

  discard = () => this.load();
}

export const romaji = new RomajiStore();
