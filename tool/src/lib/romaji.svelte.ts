import { api, errorText, type KeyName, type LineText, type RuleText } from './api';
import { matches } from './filter';

/** 画面の 1 行。`key` は描画用の印、`open` はグループ（複数の規則を表す行）を開いているか */
export type Line = LineText & { key: number; open: boolean };

/**
 * `#` のコメントで始まる、規則のまとまり。コメントの最初の行が見出し、続くコメントの行はその説明。
 * 先頭の見出しの前に規則があるときは、見出しのないまとまり（`title` が null）になる
 */
export type Group = { key: number; title: Line | null; notes: Line[]; items: Line[] };

let nextKey = 0;
const line = (text: LineText): Line => ({ ...text, key: nextKey++, open: false });
const plain = (lines: Line[]): LineText[] =>
  lines.map(({ kind, text, rules, edited }) => ({ kind, text, rules: rules.map((r) => ({ ...r })), edited }));
const snapshot = (lines: Line[]) => JSON.stringify(plain(lines));

/** 行を、見出しのコメントごとのまとまりに分ける（空行は、まとまりの切れ目になるだけ） */
export function groupsOf(lines: readonly Line[]): Group[] {
  const groups: Group[] = [];
  let current: Group | null = null;
  let afterComment = false;
  for (const l of lines) {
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
      current = { key: -1, title: null, notes: [], items: [] };
      groups.push(current);
    }
    current.items.push(l);
  }
  return groups;
}

/** メモ（`[romaji]` より上）の 1 行の文字: `# ` を除く */
const memoLine = (l: Line): string => (l.kind === 'comment' ? l.text.replace(/^#\s?/, '') : '');

/** コメントの行の見出しの文字（先頭の `#` と空白を除く） */
export const titleOf = (l: Line): string => l.text.replace(/^#+\s*/, '');

const emptyRule = (): RuleText => ({ key: '', output: '', pending: '', options: '' });

/** 文字変換表（romaji.tsv）の編集中の行。保存するまでファイルには書かない */
class RomajiStore {
  lines = $state<Line[]>([]);
  private saved = $state('[]');
  path = $state<string | null>(null);
  /** settings.lua に romaji の指定がない */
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
    this.memoDraft = text;
    const rows = text.split('\n');
    while (rows.length > 0 && rows[rows.length - 1].trim() === '') rows.pop();
    const lines = rows.map((row) =>
      line(row.trim() === '' ? { kind: 'blank', text: '', rules: [], edited: false } : { kind: 'comment', text: `# ${row}`, rules: [], edited: false }),
    );
    if (lines.length > 0) lines.push(line({ kind: 'blank', text: '', rules: [], edited: false }));
    this.lines = [...lines, ...this.lines.slice(this.headingAt)];
    this.schedule();
  }
  /** 見出しのあと（メモがないときは全部）のグループ */
  groups = $derived(groupsOf(this.hasMemo ? this.lines.slice(this.headingAt + 1) : this.lines));

  ruleCount = $derived(this.lines.reduce((n, l) => n + (l.kind === 'rules' ? l.rules.length : 0), 0));

  /** 絞り込みに合う規則の行 */
  visible(group: Group): Line[] {
    if (this.filter.trim() === '') return group.items;
    return group.items.filter((l) => l.rules.some((r) => matches(this.filter, [r.key, r.output, r.pending])));
  }

  async load(): Promise<void> {
    try {
      if (this.names.length === 0) this.names = await api.romajiKeyNames();
      const file = await api.romajiLoad();
      this.disabled = file === null;
      this.path = file?.path ?? null;
      this.lines = (file?.lines ?? []).map(line);
      this.saved = snapshot(this.lines);
      this.error = null;
      this.notice = '';
      this.problem = null;
      this.memoDraft = null;
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  toggle(key: number): void {
    const next = new Set(this.closed);
    if (!next.delete(key)) next.add(key);
    this.closed = next;
  }

  /** 規則の欄を変えた。その行は、保存するとき 1 規則 1 行に書き直す */
  touch(l: Line): void {
    l.edited = true;
    this.schedule();
  }

  /** 見出しの文字を変えた */
  setTitle(l: Line, text: string): void {
    l.text = text.trim() === '' ? '#' : `# ${text}`;
    this.schedule();
  }

  /** まとまりの最後に、空の規則を足す。足した行を返す */
  addRule(group: Group): Line {
    this.filter = '';
    const last = group.items.at(-1) ?? group.notes.at(-1) ?? group.title;
    const at = last ? this.lines.indexOf(last) + 1 : this.lines.length;
    const added = line({ kind: 'rules', text: '', rules: [emptyRule()], edited: true });
    this.lines.splice(at, 0, added);
    this.schedule();
    return added;
  }

  /** ファイルの終わりに、新しいまとまり（見出しだけ）を足す。見出しの行を返す */
  addGroup(): Line {
    this.filter = '';
    if (this.lines.length > 0 && this.lines[this.lines.length - 1].kind !== 'blank') {
      this.lines.push(line({ kind: 'blank', text: '', rules: [], edited: false }));
    }
    const title = line({ kind: 'comment', text: '# 新しいグループ', rules: [], edited: false });
    this.lines.push(title);
    this.schedule();
    return title;
  }

  /** まとまりを、見出し・説明・規則ごと取り除く（直前の空行も） */
  removeGroup(group: Group): void {
    const drop = new Set<Line>([...(group.title ? [group.title] : []), ...group.notes, ...group.items]);
    const first = this.lines.findIndex((l) => drop.has(l));
    if (first > 0 && this.lines[first - 1].kind === 'blank') drop.add(this.lines[first - 1]);
    this.lines = this.lines.filter((l) => !drop.has(l));
    this.schedule();
  }

  removeRule(l: Line, index: number): void {
    l.rules.splice(index, 1);
    l.edited = true;
    if (l.rules.length === 0) this.lines = this.lines.filter((other) => other !== l);
    this.schedule();
  }

  private schedule(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check(), 250);
  }

  /** 編集のたびに、保存できるかを確かめる（遅れて届いた古い答えは捨てる） */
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
    try {
      await api.romajiSave(plain(this.lines));
      // 書き直した行を読み込み直す（グループは展開されている）
      await this.load();
      this.notice = '保存しました。新しく入力を始めると反映されます。';
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    }
  }

  discard = () => this.load();
}

export const romaji = new RomajiStore();
