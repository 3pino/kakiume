<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import BookA from '@lucide/svelte/icons/book-a';
  import Braces from '@lucide/svelte/icons/braces';
  import History from '@lucide/svelte/icons/history';
  import Keyboard from '@lucide/svelte/icons/keyboard';
  import Languages from '@lucide/svelte/icons/languages';
  import Settings from '@lucide/svelte/icons/settings';
  import Sigma from '@lucide/svelte/icons/sigma';
  import Sparkles from '@lucide/svelte/icons/sparkles';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import Modal from '@3pino/ui-kit-web/Modal.svelte';
  import NavBar, { type NavBarItem } from '@3pino/ui-kit-web/NavBar.svelte';
  import { watchTabSlide } from '@3pino/ui-kit-web/slide.svelte';
  import { isTauri } from '@3pino/app-kit-web/core/platform';
  import { updateRestart } from '@3pino/app-kit-web/core/updateRestart';
  import { startAppShell } from '@3pino/app-kit-web/shell';
  import { showUpdateBadge, UPDATE_BADGE_LABEL } from '@3pino/app-kit-web/updater';
  import ConfirmDialog from '@3pino/app-kit-web/shell/ConfirmDialog.svelte';
  import Toasts from '@3pino/app-kit-web/shell/Toasts.svelte';
  import { api, errorText, type Page, type Start } from './lib/api';
  import { bindings } from './lib/bindings.svelte';
  import { conversion } from './lib/conversion.svelte';
  import { dictionary } from './lib/dictionary.svelte';
  import { checkImeStale } from './lib/imeStale';
  import { checkKeyScript, keyScript } from './lib/keyScript.svelte';
  import { loadStart } from './lib/start.svelte';
  import { modes } from './lib/modes.svelte';
  import { romaji } from './lib/romaji.svelte';
  import { saveForClose } from './lib/saveForClose';
  import { symbols } from './lib/symbols.svelte';
  import { ui } from './lib/ui.svelte';
  import { hasUnsavedEdits, keepEdits } from './lib/updateRestore';
  import { updater } from './lib/updater.svelte';
  import BindingsPage from './components/Bindings.svelte';
  import ConversionPage from './components/Conversion.svelte';
  import Dictionary from './components/Dictionary.svelte';
  import HistoryPage from './components/History.svelte';
  import ModesPage from './components/Modes.svelte';
  import Onboarding from './components/Onboarding.svelte';
  import { onboarding } from './lib/onboarding.svelte';
  import Register from './components/Register.svelte';
  import RomajiPage from './components/Romaji.svelte';
  import SettingsPage from './components/Settings.svelte';
  import SymbolsPage from './components/Symbols.svelte';

  let start = $state<Start | null>(null);
  let failure = $state<string | null>(null);
  let page = $state<Page>('history');
  let conversionSub = $state<'main' | 'extra' | 'custom'>('main');
  let settingsSub = $state<'main' | 'diag' | 'theme'>('main');

  const items: NavBarItem[] = $derived([
    { id: 'history', label: '学習履歴', icon: History },
    { id: 'dictionary', label: 'ユーザー辞書', icon: BookA },
    { id: 'romaji', label: 'ローマ字表', icon: Languages },
    { id: 'symbols', label: '記号入力', icon: Braces },
    { id: 'bindings', label: 'キー割り当て', icon: Keyboard },
    { id: 'modes', label: 'モード', icon: Sigma },
    { id: 'conversion', label: '変換', icon: Sparkles },
    { id: 'settings', label: '設定', icon: Settings, alert: settingsAlert() },
  ]);

  function settingsAlert(): string | null {
    const script = keyScript();
    if (script?.error) return `${script.name} に誤りがあります`;
    return showUpdateBadge(updater.state) ? UPDATE_BADGE_LABEL : null;
  }

  let mainEl = $state<HTMLElement>();
  watchTabSlide({
    host: () => mainEl,
    tab: () => page,
    order: () => items.map((i) => i.id),
    vertical: () => true,
  });

  // 画面の枠の起動（app-kit-web の startAppShell）: 右クリックのメニューと拡大を止める、Ctrl+Shift+I（Web インスペクター）、Alt+← と戻る操作でサブページから戻る、更新の確認。
  // 更新の確認は、単語登録の小さなウィンドウでは行わない（起動の情報を読んだあとで決める）。起動時・6 時間おき・フォーカスが戻ったときに確認し、同じ版の通知は 1 回のみ
  const inSubPage = () =>
    (page === 'conversion' && conversionSub !== 'main') || (page === 'settings' && settingsSub !== 'main');
  function leaveSubPage(): boolean {
    if (!inSubPage()) return false;
    conversionSub = 'main';
    settingsSub = 'main';
    return true;
  }
  startAppShell({
    nav: {
      depth: () => ui.shell.backDepth(inSubPage() ? 1 : 0),
      back: () => ui.shell.back(leaveSubPage),
    },
    // 確認（診断ログの削除を含む）を開いている間の戻る操作は、確認だけを閉じる
    confirmLayer: {
      request: () => ui.shell.confirmReq,
      pushLayer: (close) => {
        const remove = untrack(() => ui.shell.addPluginBack(close));
        return () => untrack(remove);
      },
    },
    depthKey: 'kakiumeDepth',
    backNav: 'always',
    devtoolsF12: false,
    update: () =>
      start && !start.register
        ? {
            updater,
            keyPrefix: 'kakiume-tool',
            notify: (version) =>
              ui.toast(`新しいバージョン v${version} があります`, 'info', { label: '設定を開く', run: () => (page = 'settings') }, 15_000),
          }
        : null,
  });

  // After an update started the tool again, brings back the page and the unsaved edits, before anything is shown.
  // The page wins over the one on the command line
  async function bringBack(): Promise<void> {
    updateRestart.screen('page', () => page, (value) => (page = value));
    updateRestart.screen('conversionSub', () => conversionSub, (value) => (conversionSub = value));
    updateRestart.screen('settingsSub', () => settingsSub, (value) => (settingsSub = value));
    await keepEdits(updateRestart);
  }

  // While there are unsaved edits, an update asks before it quits the tool
  $effect(() => {
    if (start && !start.register) updateRestart.work('unsaved', hasUnsavedEdits());
  });

  onMount(() => {
    if (isTauri()) {
      loadStart().then(
        async (s) => {
          page = s.page;
          // The word registration window saves and restores nothing (src-tauri/src/main.rs)
          if (!s.register) {
            await bringBack();
            // 初めての起動なら初期設定を開く。開けなくても、ツールは使える
            await onboarding.start().catch((e) => ui.toast(errorText(e), 'error'));
          }
          start = s;
        },
        (e) => (failure = errorText(e)),
      );
    } else {
      failure = 'Kakiume ツールは Tauri 版（Windows・Linux）でのみ動きます。';
    }
  });

  // Restarts an fcitx5 that runs from before an update: at the start and when the window gets the focus again (not in
  // the word registration window)
  $effect(() => {
    if (!start || start.register) return;
    const check = () => void checkImeStale();
    untrack(check);
    window.addEventListener('focus', check);
    return () => window.removeEventListener('focus', check);
  });

  // keyevent.lua の誤りは、起動時と、ウィンドウにフォーカスが戻ったときに調べる（単語登録のウィンドウでは調べない）
  $effect(() => {
    if (!start || start.register) return;
    const check = () => void checkKeyScript(page === 'settings' ? null : () => (page = 'settings'));
    untrack(check);
    window.addEventListener('focus', check);
    return () => window.removeEventListener('focus', check);
  });

  // 未保存のユーザー辞書・ローマ字表の編集があるまま閉じようとしたら、確認する（単語登録のウィンドウには編集がない）
  onMount(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    void getCurrentWindow()
      .onCloseRequested((event) => {
        if (!dictionary.dirty && !romaji.dirty && !symbols.dirty && !bindings.dirty && !modes.dirty && !conversion.dirty) return;
        event.preventDefault();
        page = dictionary.dirty
          ? 'dictionary'
          : romaji.dirty
            ? 'romaji'
            : symbols.dirty
              ? 'symbols'
              : bindings.dirty
                ? 'bindings'
                : modes.dirty
                  ? 'modes'
                  : 'conversion';
        dictionary.askBeforeClose = true;
      })
      .then((unlisten) => (off = unlisten));
    return () => off?.();
  });

  // もう一度起動されたら（メニューなど）、既存のウィンドウが前に出て、求められたページに切り替わる
  onMount(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    void listen<Page>('kakiume://page', (event) => {
      page = event.payload;
      conversionSub = 'main';
      settingsSub = 'main';
    }).then((unlisten) => (off = unlisten));
    return () => off?.();
  });

  // 開発者 CLI（3pino-works dev kakiume）の dom と eval に答える。モバイルの表示は無いので、mobile は非対応を返す
  onMount(() => {
    if (!isTauri()) return;
    let active = true;
    let stop: (() => void) | undefined;
    void import('@3pino/app-kit-web/dev')
      .then(({ startDevCliBridge }) => startDevCliBridge())
      .then((unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  });

  async function saveAndClose() {
    const result = await saveForClose(page);
    if (result === 'saved') {
      await api.quit();
      return;
    }
    dictionary.askBeforeClose = false;
    if (result !== 'failed') page = result;
  }
</script>

{#if failure}
  <p class="page-empty">{failure}</p>
{:else if start?.register}
  <Register reading={start.register.reading} surface={start.register.surface} />
{:else if start && onboarding.mode}
  <Onboarding />
{:else if start}
  <div class="shell">
    <main class="shell-main" bind:this={mainEl}>
      {#if page === 'history'}
        <HistoryPage />
      {:else if page === 'dictionary'}
        <Dictionary />
      {:else if page === 'romaji'}
        <RomajiPage />
      {:else if page === 'symbols'}
        <SymbolsPage />
      {:else if page === 'bindings'}
        <BindingsPage />
      {:else if page === 'modes'}
        <ModesPage />
      {:else if page === 'conversion'}
        <ConversionPage bind:subpage={conversionSub} />
      {:else}
        <SettingsPage bind:subpage={settingsSub} />
      {/if}
    </main>
    <NavBar
      class="app-nav-bar nav-bar-side"
      label="ページ"
      {items}
      selected={page}
      onselect={(id) => {
        page = id as Page;
        if (id === 'conversion') conversionSub = 'main';
        if (id === 'settings') settingsSub = 'main';
      }}
    />
  </div>
{/if}

{#if dictionary.askBeforeClose}
  <Modal title="未保存の変更" onclose={() => (dictionary.askBeforeClose = false)} width={460}>
    <p class="confirm-message">
      {[
        dictionary.dirty ? 'ユーザー辞書' : '',
        romaji.dirty ? 'ローマ字表' : '',
        symbols.dirty ? '記号入力' : '',
        bindings.dirty ? 'キー割り当て' : '',
        modes.dirty ? 'モード' : '',
        conversion.dirty ? '変換' : '',
      ].filter(Boolean).join('・')}の変更が保存されていません。
    </p>
    <div class="modal-actions">
      <Button onclick={() => (dictionary.askBeforeClose = false)}>キャンセル</Button>
      <Button variant="danger" onclick={() => api.quit()}>保存せずに閉じる</Button>
      <Button variant="primary" onclick={saveAndClose}>保存して閉じる</Button>
    </div>
  </Modal>
{/if}
<Toasts toasts={ui.shell.toasts} dismiss={(id) => ui.shell.dismiss(id)} />
<ConfirmDialog request={ui.shell.confirmReq} />

<style>
  .confirm-message {
    margin: 0 0 18px;
    color: var(--text-muted);
    font-size: var(--fs-base);
  }
</style>
