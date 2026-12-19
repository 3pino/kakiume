<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import BookA from '@lucide/svelte/icons/book-a';
  import Braces from '@lucide/svelte/icons/braces';
  import History from '@lucide/svelte/icons/history';
  import Keyboard from '@lucide/svelte/icons/keyboard';
  import Languages from '@lucide/svelte/icons/languages';
  import Settings from '@lucide/svelte/icons/settings';
  import Sparkles from '@lucide/svelte/icons/sparkles';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import Modal from '@3pino/ui-kit-web/Modal.svelte';
  import NavBar, { type NavBarItem } from '@3pino/ui-kit-web/NavBar.svelte';
  import { watchTabSlide } from '@3pino/ui-kit-web/slide.svelte';
  import { isBackKey, startBackNav, type BackNav } from '@3pino/app-kit-web/core/backNav';
  import { startContextMenuGuard } from '@3pino/app-kit-web/core/contextMenu';
  import { isTauri } from '@3pino/app-kit-web/core/platform';
  import { startZoomGuard } from '@3pino/app-kit-web/core/viewport';
  import { showUpdateBadge, startUpdateWatch, UPDATE_BADGE_LABEL } from '@3pino/app-kit-web/updater';
  import ConfirmDialog from '@3pino/app-kit-web/shell/ConfirmDialog.svelte';
  import Toasts from '@3pino/app-kit-web/shell/Toasts.svelte';
  import { api, errorText, type Page, type Start } from './lib/api';
  import { bindings } from './lib/bindings.svelte';
  import { conversion } from './lib/conversion.svelte';
  import { dictionary } from './lib/dictionary.svelte';
  import { loadStart } from './lib/start.svelte';
  import { romaji } from './lib/romaji.svelte';
  import { symbols } from './lib/symbols.svelte';
  import { ui } from './lib/ui.svelte';
  import { updater } from './lib/updater.svelte';
  import BindingsPage from './components/Bindings.svelte';
  import ConversionPage from './components/Conversion.svelte';
  import Dictionary from './components/Dictionary.svelte';
  import HistoryPage from './components/History.svelte';
  import Register from './components/Register.svelte';
  import RomajiPage from './components/Romaji.svelte';
  import SettingsPage from './components/Settings.svelte';
  import SymbolsPage from './components/Symbols.svelte';

  let start = $state<Start | null>(null);
  let failure = $state<string | null>(null);
  let page = $state<Page>('history');
  let conversionSub = $state<'main' | 'extra' | 'custom'>('main');
  let backNav: BackNav | undefined;
  let stopWatch: (() => void) | undefined;

  const items: NavBarItem[] = $derived([
    { id: 'history', label: '学習履歴', icon: History },
    { id: 'dictionary', label: 'ユーザー辞書', icon: BookA },
    { id: 'romaji', label: 'ローマ字表', icon: Languages },
    { id: 'symbols', label: '記号入力', icon: Braces },
    { id: 'bindings', label: 'キー割り当て', icon: Keyboard },
    { id: 'conversion', label: '変換', icon: Sparkles },
    { id: 'settings', label: '設定', icon: Settings, alert: showUpdateBadge(updater.state) ? UPDATE_BADGE_LABEL : null },
  ]);

  let mainEl = $state<HTMLElement>();
  watchTabSlide({
    host: () => mainEl,
    tab: () => page,
    order: () => items.map((i) => i.id),
    vertical: () => true,
  });

  onMount(() => {
    // 右クリックの WebView の既定のメニューは出さない。拡大（Ctrl+ホイールなど）は止める
    const stopMenu = startContextMenuGuard();
    const stopZoom = startZoomGuard();
    // Ctrl+Shift+I: Web インスペクター（見えない・調べたいとき） / Alt+←: サブページから戻る
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'i') {
        e.preventDefault();
        void api.openDevtools();
        return;
      }
      if (isBackKey(e) && page === 'conversion' && conversionSub !== 'main') {
        e.preventDefault();
        conversionSub = 'main';
      }
    };
    window.addEventListener('keydown', onKeyDown);
    backNav = startBackNav(
      {
        depth: () => (page === 'conversion' && conversionSub !== 'main' ? 1 : 0),
        back: () => {
          if (page === 'conversion' && conversionSub !== 'main') {
            conversionSub = 'main';
            return true;
          }
          return false;
        },
      },
      history,
      window,
      { depthKey: 'kakiumeDepth' },
    );
    backNav.sync();
    if (isTauri()) {
      loadStart().then(
        (s) => {
          start = s;
          page = s.page;
          // 単語登録の小さなウィンドウでは確認しない。起動時・6 時間おき・フォーカスが戻ったときに確認し、同じ版は 1 回だけ知らせる
          if (!s.register)
            stopWatch = startUpdateWatch({
              updater,
              keyPrefix: 'kakiume-tool',
              notify: (version) =>
                ui.toast(`新しいバージョン v${version} があります`, 'info', { label: '設定を開く', run: () => (page = 'settings') }, 15_000),
            });
        },
        (e) => (failure = errorText(e)),
      );
    } else {
      failure = 'Kakiume ツールは Tauri 版（Windows・Linux）でだけ動きます。';
    }
    return () => {
      stopMenu();
      stopZoom();
      window.removeEventListener('keydown', onKeyDown);
      backNav?.stop();
      stopWatch?.();
    };
  });

  $effect(() => {
    void page;
    void conversionSub;
    backNav?.sync();
  });

  // 未保存のユーザー辞書・ローマ字表の編集があるまま閉じようとしたら、確認する（単語登録のウィンドウには編集がない）
  onMount(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    void getCurrentWindow()
      .onCloseRequested((event) => {
        if (!dictionary.dirty && !romaji.dirty && !symbols.dirty && !bindings.dirty && !conversion.dirty) return;
        event.preventDefault();
        page = dictionary.dirty
          ? 'dictionary'
          : romaji.dirty
            ? 'romaji'
            : symbols.dirty
              ? 'symbols'
              : bindings.dirty
                ? 'bindings'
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
    }).then((unlisten) => (off = unlisten));
    return () => off?.();
  });

  async function saveAndClose() {
    const saved =
      (!dictionary.dirty || (await dictionary.save())) &&
      (!romaji.dirty || (await romaji.save())) &&
      (!symbols.dirty || (await symbols.save())) &&
      (!bindings.dirty || (await bindings.save())) &&
      (!conversion.dirty || (await conversion.save()));
    if (saved) await api.quit();
    else dictionary.askBeforeClose = false;
  }
</script>

{#if failure}
  <p class="empty">{failure}</p>
{:else if start?.register}
  <Register reading={start.register.reading} surface={start.register.surface} />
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
      {:else if page === 'conversion'}
        <ConversionPage bind:subpage={conversionSub} />
      {:else}
        <SettingsPage />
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
      }}
    />
  </div>
{/if}

{#if dictionary.askBeforeClose}
  <Modal title="未保存の変更" onclose={() => (dictionary.askBeforeClose = false)} width={400}>
    <p class="confirm-message">
      {[
        dictionary.dirty ? 'ユーザー辞書' : '',
        romaji.dirty ? 'ローマ字表' : '',
        symbols.dirty ? '記号入力' : '',
        bindings.dirty ? 'キー割り当て' : '',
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
