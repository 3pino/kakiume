// kakiume の新しい版の確認（土台 @3pino/app-kit-web/updater の Updater を、GitHub の Releases につないだもの）。
// kakiume は IME 本体（fcitx5 のアドオン・Windows の DLL）とツールで 1 つの版。ツールだけを自動で入れ替えると
// 本体と版がずれるので、新しい版を知らせるだけにして、入れるのはリリースのページから手で行う。
import { isNewer } from '@3pino/app-kit-web/core/semver';
import { isTauri } from '@3pino/app-kit-web/core/platform';
import { Updater, type UpdateBackend, type DesktopUpdate } from '@3pino/app-kit-web/updater';
import { ui } from './ui.svelte';

export const REPO = '3pino/kakiume';
export const RELEASES_URL = `https://github.com/${REPO}/releases/latest`;

type LatestRelease = { tag_name: string; body: string | null };

async function currentVersion(): Promise<string> {
  const { getVersion } = await import('@tauri-apps/api/app');
  return getVersion();
}

/** 最新のリリース（下書き・プレリリースは含まれない）。GitHub の API は未認証だと 1 時間に 60 回までなので、確認は間をあけて行う */
async function fetchLatest(): Promise<LatestRelease | null> {
  const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
    headers: { Accept: 'application/vnd.github+json' },
    cache: 'no-store',
  });
  if (res.status === 404) return null; // まだリリースがない
  if (res.status === 403 || res.status === 429) throw new Error('GitHub への問い合わせの上限に達しました。しばらくしてからもう一度確認してください');
  if (!res.ok) throw new Error(`GitHub に接続できません (HTTP ${res.status})`);
  return (await res.json()) as LatestRelease;
}

export function githubUpdateBackend(): UpdateBackend {
  return {
    kind: () => 'desktop',
    version: currentVersion,
    async checkDesktop(): Promise<DesktopUpdate | null> {
      const [latest, current] = await Promise.all([fetchLatest(), currentVersion()]);
      if (!latest) return null;
      const version = latest.tag_name.replace(/^v/, '');
      if (!isNewer(version, current)) return null;
      return {
        version,
        body: latest.body,
        // 自動では入れない（上の理由）。画面の「アップデート」はリリースのページを開く（下の updater.install）
        async downloadAndInstall() {
          throw new Error('kakiume は自動では入れ替えません');
        },
        async close() {},
      };
    },
    async relaunch() {},
    async fetchLatestAndroid() {
      throw new Error('Android は対象外です');
    },
    async canInstallAndroid() {
      return false;
    },
    async openInstallSettings() {},
    async downloadAndInstallAndroid() {},
    async openReleasePage() {
      const { openUrl } = await import('@tauri-apps/plugin-opener');
      await openUrl(RELEASES_URL);
    },
  };
}

const core = new Updater(githubUpdateBackend(), isTauri());

/**
 * 設定の部品（UpdateSettings）と裏の確認（updateWatch）が使う口。Updater と同じ形で、
 * 「アップデート」を押したときは、入れ替えではなくリリースのページを開く。
 */
export const updater = {
  get supported() {
    return core.supported;
  },
  get version() {
    return core.version;
  },
  get state() {
    return core.state;
  },
  loadVersion: () => core.loadVersion(),
  check: (opts?: { quiet?: boolean }) => core.check(opts),
  install: openReleasePage,
  openReleasePage,
};

/** 開けなかったときは、黙らずに知らせる（ブラウザの起動に失敗した・開く URL の権限がない、など） */
async function openReleasePage(): Promise<void> {
  try {
    await core.openReleasePage();
  } catch (e) {
    ui.toast(`リリースのページを開けませんでした (${e instanceof Error ? e.message : String(e)})。${RELEASES_URL} を開いてください`, 'error', undefined, 12_000);
  }
}
