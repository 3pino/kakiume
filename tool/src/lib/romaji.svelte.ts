import { api, errorText, type LineText } from './api';
import { matches } from './filter';

/** 画面の 1 行。`key` は描画用の印、`open` はグループ（複数の規則を表す行）を開いているか */
export type Line = LineText & { key: number; open: boolean };

/** 見出し（`[romaji]` など）で区切った、行のまとまり。先頭の見出しがなければ romaji の続き */
export type Block = { key: number; name: string; header: Line | null; lines: Line[]; hasRules: boolean };

let nextKey = 0;
const line = (text: LineText): Line => ({ ...text, key: nextKey++, open: false });
const plain = (lines: Line[]): LineText[] =>
  lines.map(({ kind, text, section, rules, edited }) => ({ kind, text, section, rules: rules.map((r) => ({ ...r })), edited }));
const snapshot = (lines: Line[]) => JSON.stringify(plain(lines));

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
  /** 閉じている見出し（Block.key ではなく、見出しの行の key。先頭の見出しなしは -1） */
  closed = $state.raw<Set<number>>(new Set());
  private checking = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  dirty = $derived(snapshot(this.lines) !== this.saved);

  blocks = $derived.by(() => {
    const blocks: Block[] = [{ key: -1, name: 'romaji', header: null, lines: [], hasRules: false }];
    for (const l of this.lines) {
      if (l.kind === 'section') blocks.push({ key: l.key, name: l.text, header: l, lines: [], hasRules: false });
      else {
        const block = blocks[blocks.length - 1];
        block.lines.push(l);
        if (l.kind === 'rules') block.hasRules = true;
      }
    }
    // 見出しなしの先頭に何もなければ出さない
    return blocks.filter((b, at) => at > 0 || b.lines.some((l) => l.kind !== 'blank'));
  });

  ruleCount = $derived(this.lines.reduce((n, l) => n + (l.kind === 'rules' ? l.rules.length : 0), 0));

  /** 絞り込みに合う行（コメントと、規則のないものは、絞り込み中は出さない） */
  visible(block: Block): Line[] {
    const filtering = this.filter.trim() !== '';
    return block.lines.filter((l) => {
      if (l.kind === 'blank') return false;
      if (l.kind === 'comment') return !filtering;
      return !filtering || l.rules.some((r) => matches(this.filter, [r.key, r.output, r.pending]));
    });
  }

  async load(): Promise<void> {
    try {
      const file = await api.romajiLoad();
      this.disabled = file === null;
      this.path = file?.path ?? null;
      this.lines = (file?.lines ?? []).map(line);
      this.saved = snapshot(this.lines);
      this.error = null;
      this.notice = '';
      this.problem = null;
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

  add(blockName: string): void {
    this.filter = '';
    const at = this.lastIndexOf(blockName);
    const added = line({ kind: 'rules', text: '', section: blockName, rules: [{ key: '', output: '', pending: '', options: '' }], edited: true });
    this.lines.splice(at, 0, added);
    this.schedule();
  }

  remove(l: Line, index: number): void {
    l.rules.splice(index, 1);
    l.edited = true;
    if (l.rules.length === 0) this.lines = this.lines.filter((other) => other !== l);
    this.schedule();
  }

  // 見出しのまとまりの、最後の（空行でない）行の次
  private lastIndexOf(blockName: string): number {
    let start = 0;
    let end = this.lines.length;
    const heading = this.lines.findIndex((l) => l.kind === 'section' && l.text === blockName);
    if (heading >= 0) start = heading + 1;
    else if (blockName !== 'romaji') return end;
    for (let i = start; i < this.lines.length; i++) {
      if (this.lines[i].kind === 'section') {
        end = i;
        break;
      }
    }
    while (end > start && this.lines[end - 1].kind === 'blank') end--;
    return end;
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
      this.error = null;
      this.notice = '保存しました。新しく入力を始めると反映されます。';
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
