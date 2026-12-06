import { api, errorText, type Commit } from './api';
import { matches } from './filter';

/** 学習履歴（確定 1 回が 1 行。新しいものが先） */
class HistoryStore {
  commits = $state.raw<Commit[]>([]);
  paused = $state(false);
  /** 学習が無効（settings.jsonc の learning） */
  disabled = $state(false);
  loaded = $state(false);
  error = $state<string | null>(null);
  filter = $state('');

  visible = $derived(this.commits.filter((commit) => matches(this.filter, [commit.reading, commit.surface])));

  async load(): Promise<void> {
    try {
      const history = await api.historyLoad();
      this.disabled = history === null;
      this.commits = history?.commits ?? [];
      this.paused = history?.paused ?? false;
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    }
    this.loaded = true;
  }

  /** 操作を行い、結果を読み直す（失敗は読み直したあとも見えるように残す） */
  private async act(run: () => Promise<void>): Promise<void> {
    let failed: string | null = null;
    try {
      await run();
    } catch (e) {
      failed = errorText(e);
    }
    await this.load();
    if (failed) this.error = failed;
  }

  forget = (id: string) => this.act(() => api.historyForget(id));
  clear = () => this.act(() => api.historyClear());
  setPaused = (paused: boolean) => this.act(() => api.historySetPaused(paused));
}

export const history = new HistoryStore();

/** 表記に載せる、学習した中身（文節・単語・直前の文節との組） */
export function details(commit: Commit): string {
  return commit.entries
    .map((entry) => {
      const kind = entry.manual ? '手動' : '確定';
      return entry.before === null
        ? `${kind}　${entry.surface}　（${entry.reading}）`
        : `${kind}　${entry.before} | ${entry.surface}　（${entry.reading}）`;
    })
    .join('\n');
}
