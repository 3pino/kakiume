<script lang="ts">
  import { onMount } from 'svelte';
  import FileText from '@lucide/svelte/icons/file-text';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import ListChecks from '@lucide/svelte/icons/list-checks';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import Icon from '@3pino/ui-kit-web/Icon.svelte';
  import Page from '@3pino/ui-kit-web/Page.svelte';
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import { watchSubSlide } from '@3pino/ui-kit-web/slide.svelte';
  import DiagnosticsPage from '@3pino/app-kit-web/diag/DiagnosticsPage.svelte';
  import DiagnosticsRow from '@3pino/app-kit-web/diag/DiagnosticsRow.svelte';
  import SettingsField from '@3pino/app-kit-web/settings/SettingsField.svelte';
  import UpdateSettings from '@3pino/app-kit-web/updater/UpdateSettings.svelte';
  import ThemePage from '@3pino/app-kit-web/theme/ThemePage.svelte';
  import ThemeRow from '@3pino/app-kit-web/theme/ThemeRow.svelte';
  import { sharedTheme } from '../lib/sharedTheme';
  import CandidatePreview from './CandidatePreview.svelte';
  import type { SettingBinding, SettingControl } from '@3pino/app-kit-web/settings';
  import { api, errorText, type Paths } from '../lib/api';
  import { keyScript, scriptProblem } from '../lib/keyScript.svelte';
  import { onboarding } from '../lib/onboarding.svelte';
  import { paths } from '../lib/start.svelte';
  import { theme, parseTheme } from '../lib/theme.svelte';
  import { ui } from '../lib/ui.svelte';
  import { updater } from '../lib/updater.svelte';

  let { subpage = $bindable<'main' | 'diag' | 'theme'>('main') }: { subpage?: 'main' | 'diag' | 'theme' } = $props();
  watchSubSlide(() => subpage, (s) => (s === 'main' ? 0 : 1));

  const found = $derived(paths());
  const script = $derived(keyScript());
  const none = '（無効）';
  const settingsHelp = '設定の変更は settings.jsonc を編集してください。';

  const themeBinding: SettingBinding = {
    get: () => theme.pref,
    set: (value) => theme.set(parseTheme(String(value))),
  };
  const themeSpec: SettingControl = {
    type: 'segmented',
    options: [
      { value: 'system', label: '自動', icon: 'monitor' },
      { value: 'light', label: 'ライト', icon: 'sun' },
      { value: 'dark', label: 'ダーク', icon: 'moon' },
    ],
  };

  onMount(() => {
    void updater.loadVersion();
  });

  function dictionarySummary(p: Paths | null): string {
    if (!p) return none;
    const files = p.dictionaries ?? [];
    if (files.length === 0) {
      return p.dictionariesDir ? `${p.dictionariesDir}（未配置）` : none;
    }
    const names = files.map((file) => file.split(/[/\\]/).pop() ?? file);
    if (p.dictionariesDir) {
      return `${p.dictionariesDir}（${names.join(', ')}）`;
    }
    return files[0];
  }

  async function openScript() {
    try {
      await api.keyeventOpen();
    } catch (e) {
      ui.toast(errorText(e), 'error');
    }
  }

  async function open(target: 'folder' | 'file') {
    try {
      await api.openSettings(target);
    } catch (e) {
      ui.toast(errorText(e), 'error');
    }
  }
</script>

{#if subpage === 'diag'}
  <DiagnosticsPage
    onback={() => (subpage = 'main')}
    notify={(text, kind, action) => ui.toast(text, kind, action)}
  />
{:else if subpage === 'theme'}
  <ThemePage theme={sharedTheme} onback={() => (subpage = 'main')}>
    <CandidatePreview />
  </ThemePage>
{:else}
<Page title="設定">
  <Section title="外観">
    <SettingsField label="明暗" binding={themeBinding} spec={themeSpec} />
    <ThemeRow theme={sharedTheme} onclick={() => (subpage = 'theme')} />
  </Section>

  <Section title="ファイル">
    {#if found?.error}
      <StatusLine kind="error">読み込みエラー: {found.error}</StatusLine>
    {/if}
    <SettingRow name="設定ファイル" description={found?.settings ?? none} />
    <SettingRow name="学習履歴" description={found?.learning ?? none} />
    <SettingRow name="ユーザー辞書" description={found?.userDictionary ?? none} />
    <SettingRow name="記号入力" description={found?.symbols ?? none} />
    <SettingRow name="辞書" description={dictionarySummary(found)} />
    <SettingRow name="設定フォルダ" description="設定・学習履歴・ユーザー辞書・dictionaries・custom-dictionaries の置き場所">
      {#snippet control()}
        <Button icon={FolderOpen} disabled={!found?.settings} onclick={() => open('folder')}>開く</Button>
      {/snippet}
    </SettingRow>
    <SettingRow name="settings.jsonc" description={settingsHelp}>
      {#snippet control()}
        <Button icon={FileText} disabled={!found?.settings} onclick={() => open('file')}>開く</Button>
      {/snippet}
    </SettingRow>
    {#if script}
      <SettingRow name={script.name} description={script.path}>
        {#snippet control()}
          <Button icon={FileText} disabled={script.error?.kind === 'missing'} onclick={openScript}>開く</Button>
        {/snippet}
      </SettingRow>
      {#if script.error}
        <StatusLine kind="error">{scriptProblem(script.error)}</StatusLine>
        {#if script.error.source}<pre class="script-source">{script.error.source}</pre>{/if}
      {:else}
        <StatusLine kind="ok">誤りなし</StatusLine>
      {/if}
    {/if}
  </Section>

  <Section title="アプリについて">
    <div class="about">
      <Icon icon="kakiume-logo" size={40} class="about-logo" />
      <div class="setting-row-name">Kakiume ツール</div>
    </div>
    <SettingRow name="初期設定" icon={ListChecks}>
      {#snippet control()}
        <Button onclick={() => onboarding.open('again').catch((e) => ui.toast(errorText(e), 'error'))}>開く</Button>
      {/snippet}
    </SettingRow>
    <UpdateSettings {updater} appName="Kakiume" notify={(text) => ui.toast(text)} />
    <DiagnosticsRow onclick={() => (subpage = 'diag')} />
  </Section>
</Page>
{/if}
