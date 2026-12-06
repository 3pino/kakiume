import { api, errorText, type Word } from './api';
import { matches } from './filter';

export type Row = { key: number; word: Word };

let nextKey = 0;
const row = (word: Word): Row => ({ key: nextKey++, word });
const snapshot = (rows: Row[]) => JSON.stringify(rows.map((r) => r.word));

/** ユーザー辞書の編集中の表。保存するまでファイルには書かない */
class DictionaryStore {
  rows = $state<Row[]>([]);
  private saved = $state('[]');
  /** ユーザー辞書が無効（settings.jsonc の user_dictionary） */
  disabled = $state(false);
  loaded = $state(false);
  filter = $state('');
  error = $state<string | null>(null);
  /** 保存したあとなどの知らせ */
  notice = $state('');
  /** 行（key）ごとの、保存できない理由 */
  problems = $state.raw<Map<number, string>>(new Map());
  /** 辞書に品詞表があるか（無いと、登録した語は変換に使われない） */
  hasPos = $state<boolean | null>(null);
  /** 閉じようとしたとき、未保存の変更を確かめている */
  askBeforeClose = $state(false);
  private checking = 0;

  dirty = $derived(snapshot(this.rows) !== this.saved);
  /** 保存できない最初の行と理由 */
  firstProblem = $derived.by(() => {
    const at = this.rows.findIndex((r) => this.problems.has(r.key));
    return at < 0 ? null : `${at + 1} 行目: ${this.problems.get(this.rows[at].key)}`;
  });
  visible = $derived(
    this.rows.filter((r) => matches(this.filter, [r.word.reading, r.word.surface, r.word.comment])),
  );

  async load(): Promise<void> {
    try {
      const dictionary = await api.dictionaryLoad();
      this.disabled = dictionary === null;
      this.rows = (dictionary?.words ?? []).map(row);
      this.saved = snapshot(this.rows);
      this.error = null;
      this.notice =
        dictionary && dictionary.skipped > 0
          ? `読み込めない行を ${dictionary.skipped} 行読み飛ばしました（保存すると消えます）`
          : '';
      await this.check();
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  async loadPos(): Promise<void> {
    try {
      this.hasPos = await api.dictionaryHasPos();
    } catch {
      this.hasPos = null;
    }
  }

  /** 編集のたびに、保存できない行を確かめる（遅れて届いた古い答えは捨てる） */
  async check(): Promise<void> {
    const ticket = ++this.checking;
    const rows = [...this.rows];
    try {
      const problems = await api.dictionaryCheck(rows.map((r) => $state.snapshot(r.word)));
      if (ticket !== this.checking) return;
      this.problems = new Map(rows.flatMap((r, at) => (problems[at] ? [[r.key, problems[at]] as [number, string]] : [])));
    } catch (e) {
      this.error = errorText(e);
    }
  }

  add(posLabel: string): void {
    this.filter = '';
    this.rows.push(row({ reading: '', surface: '', pos: posLabel, comment: '' }));
    void this.check();
  }

  remove(key: number): void {
    this.rows = this.rows.filter((r) => r.key !== key);
    void this.check();
  }

  /** 保存できたか */
  async save(): Promise<boolean> {
    if (this.firstProblem) {
      this.error = this.firstProblem;
      return false;
    }
    try {
      await api.dictionarySave(this.rows.map((r) => $state.snapshot(r.word)));
      this.saved = snapshot(this.rows);
      this.error = null;
      this.notice = '保存しました。新しく入力を始めると反映されます。';
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    }
  }

  discard = () => this.load();
}

export const dictionary = new DictionaryStore();
