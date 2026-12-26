// Looks for a new version of Kakiume (app-kit-web's Updater). Before it is installed, the tool saves what is unsaved and
// quits, and the new version brings it back (tauri-plugin-update-restart of 3pino/tauri-kit).
// - Windows: Tauri's updater runs the installer (NSIS) named in the signed latest.json of the release. It installs the
//   IME (the TSF DLL) and the tool together, so their versions never differ.
// - Linux: the same updater installs the .deb (asks for the password). The addon is in the .deb too. An install by
//   install.sh (tar.gz) finds no matching version and is replaced by hand.
// - Other systems (not distributed): only the latest GitHub release is looked at (githubUpdateBackend), and
//   "アップデート" opens its page.
import { isNewer } from '@3pino/app-kit-web/core/semver';
import { isTauri, osName } from '@3pino/app-kit-web/core/platform';
import { createGithubUpdateBackend, Updater, type UpdateBackend, type DesktopUpdate } from '@3pino/app-kit-web/updater';
import { api } from './api';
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
          throw new Error('Kakiume は自動では入れ替えません');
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

/**
 * Windows and Linux (.deb): the shared createGithubUpdateBackend (Tauri's updater, which checks the signature of
 * latest.json), with the restart of fcitx5 after an install on Linux
 */
export function tauriUpdateBackend(): UpdateBackend {
  const base = createGithubUpdateBackend({ repo: REPO, kind: () => 'desktop' });
  if (osName() !== 'linux') return base;
  return {
    ...base,
    // After the .deb is installed and before the tool restarts, fcitx5 restarts to load the new addon. When that
    // fails the tool restarts all the same, and tries again (lib/imeStale.ts)
    afterInstall: async () => void (await api.reloadIme()),
  };
}

/** アプリから入れ替える（Windows はインストーラー、Linux は .deb。disnans と同じ）。.deb でなく install.sh で入れた Linux は、アップデーターが対応する版を見つけられないので、手で入れ替える */
const selfUpdate = osName() === 'windows' || osName() === 'linux';

const core = new Updater(selfUpdate ? tauriUpdateBackend() : githubUpdateBackend(), isTauri(), { confirm: ui.confirm });

/**
 * 設定の部品（UpdateSettings）と裏の確認（updateWatch）が使うインターフェース。Updater と同じ形。
 * 「アップデート」を押したとき、Windows・Linux は入れ替える。その他の OS はリリースのページを開く。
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
  install: () => (selfUpdate ? core.install() : openReleasePage()),
  openReleasePage,
};

/** 開けなかったときは、黙らずにエラーを表示する（ブラウザの起動に失敗した・開く URL の権限がない、など） */
async function openReleasePage(): Promise<void> {
  try {
    await core.openReleasePage();
  } catch (e) {
    ui.toast(`リリースのページを開けませんでした (${e instanceof Error ? e.message : String(e)})。${RELEASES_URL} を開いてください`, 'error', undefined, 12_000);
  }
}
