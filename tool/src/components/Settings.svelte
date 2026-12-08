<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import Download from '@lucide/svelte/icons/download';
  import FileText from '@lucide/svelte/icons/file-text';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import Icon from '@3pino/ui-kit-web/Icon.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import Toggle from '@3pino/ui-kit-web/Toggle.svelte';
  import SettingsField from '@3pino/app-kit-web/settings/SettingsField.svelte';
  import UpdateSettings from '@3pino/app-kit-web/updater/UpdateSettings.svelte';
  import type { SettingBinding, SettingControl } from '@3pino/app-kit-web/settings';
  import { isTauri } from '@3pino/app-kit-web/core/platform';
  import { api, errorText, type ConversionProgress, type ExtraDictionary, type Paths } from '../lib/api';
  import { conversion, formatProgress, progressPercent } from '../lib/conversion.svelte';
  import { loadStart, paths } from '../lib/start.svelte';
  import { theme, parseTheme } from '../lib/theme.svelte';
  import { ui } from '../lib/ui.svelte';
  import { updater } from '../lib/updater.svelte';

  const found = $derived(paths());
  const none = '（無効）';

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

  $effect(() => {
    const text = conversion.notice;
    if (text !== '' && !conversion.saving && !conversion.installing) {
      conversion.notice = '';
      ui.toast(text);
    }
  });

  onMount(() => {
    void updater.loadVersion();
    void conversion.load(true);
    let off: (() => void) | undefined;
    if (isTauri()) {
      void listen<ConversionProgress>('kakiume://conversion-progress', (event) => {
        conversion.progress = event.payload;
      }).then((unlisten) => (off = unlisten));
    }
    return () => off?.();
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

  function extraDictionaryDescription(dict: ExtraDictionary): string {
    if (!dict.installed) return dict.description;
    const state = dict.enabled ? '有効' : '無効';
    return `${dict.description}（導入済み・${state}: ${dict.resolvedPath}）`;
  }

  async function installExtraDictionary(id: string, name: string) {
    if (await conversion.installExtraDictionary(id, name)) {
      await loadStart();
    }
  }

  async function removeExtraDictionary(id: string, name: string) {
    if (await conversion.removeExtraDictionary(id, name)) {
      await loadStart();
    }
  }

  async function toggleDictionary(target: string, name: string, enabled: boolean) {
    if (await conversion.setDictionaryEnabled(target, name, enabled)) {
      await loadStart();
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

<div class="page">
  <PanelBar><h1 class="page-title">設定</h1></PanelBar>
  <div class="page-settings scroll">
    <div class="page-inner">
      <Section title="外観">
        <SettingsField label="テーマ" binding={themeBinding} spec={themeSpec} />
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
        <SettingRow name="設定フォルダー" description="設定・学習履歴・ユーザー辞書・dictionaries の置き場所">
          {#snippet control()}
            <Button icon={FolderOpen} disabled={!found?.settings} onclick={() => open('folder')}>開く</Button>
          {/snippet}
        </SettingRow>
        <SettingRow name="settings.jsonc" description="設定の変更は settings.jsonc を編集してください。変更は入力中のアプリを再起動すると反映されます。">
          {#snippet control()}
            <Button icon={FileText} disabled={!found?.settings} onclick={() => open('file')}>開く</Button>
          {/snippet}
        </SettingRow>
      </Section>

      {#if (conversion.page?.extraDictionaries?.length ?? 0) > 0}
        <Section title="追加辞書">
          {#if conversion.error}
            <StatusLine kind="error">{conversion.error}</StatusLine>
          {/if}
          {#if conversion.loaded && conversion.page && !conversion.page.editable}
            <StatusLine kind="warn">
              設定ファイルが settings.jsonc ではないため、この画面からは追加辞書を変更できません。
            </StatusLine>
          {:else if conversion.page && !conversion.page.dictionaryExists}
            <StatusLine kind="muted">
              dictionaries/ フォルダー内の .kdict をすべて読み込みます。先に「変換」ページで「Mozc 最新辞書」をインストールすると追加辞書を導入できます。
            </StatusLine>
          {:else}
            <p class="settings-section-note">
              dictionaries/ フォルダー内の .kdict をすべて自動で読み込みます（追加・削除は再起動後に反映）。
            </p>
          {/if}

          {#each conversion.page?.extraDictionaries ?? [] as dict (dict.id)}
            <SettingRow name={dict.name} description={extraDictionaryDescription(dict)}>
              {#snippet control()}
                <div class="extra-dict-actions">
                  {#if dict.installed}
                    <Toggle
                      checked={dict.enabled}
                      label={`${dict.name} を有効にする`}
                      disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                      onchange={(enabled) => toggleDictionary(dict.relativePath, dict.name, enabled)}
                    />
                  {/if}
                  <Button
                    icon={Download}
                    disabled={
                      !conversion.page?.editable ||
                      !conversion.page?.dictionaryExists ||
                      !!conversion.installing ||
                      conversion.saving
                    }
                    onclick={() => installExtraDictionary(dict.id, dict.name)}
                  >
                    {conversion.installing === dict.id
                      ? '導入中…'
                      : dict.installed
                        ? '再取得'
                        : 'インストール'}
                  </Button>
                  {#if dict.installed}
                    <Button
                      variant="ghost"
                      icon={Trash2}
                      disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                      onclick={() => removeExtraDictionary(dict.id, dict.name)}
                    >
                      削除
                    </Button>
                  {/if}
                </div>
              {/snippet}
            </SettingRow>
          {/each}

          {#each conversion.page?.customDictionaries ?? [] as custom (custom.relativePath)}
            <SettingRow
              name={custom.name}
              description={`カスタム辞書（${custom.enabled ? '有効' : '無効'}: ${custom.resolvedPath}）`}
            >
              {#snippet control()}
                <Toggle
                  checked={custom.enabled}
                  label={`${custom.name} を有効にする`}
                  disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                  onchange={(enabled) => toggleDictionary(custom.relativePath, custom.name, enabled)}
                />
              {/snippet}
            </SettingRow>
          {/each}

          {#if conversion.installing}
            <div class="progress-box">
              <div class="progress-text">
                {conversion.progress
                  ? formatProgress(conversion.progress)
                  : conversion.installing === 'mozc'
                    ? 'Mozc 辞書の準備中…'
                    : conversion.installing === 'zenz'
                      ? 'zenz モデルの準備中…'
                      : '追加辞書の準備中…'}
              </div>
              {#if conversion.progress && progressPercent(conversion.progress) !== null}
                <progress
                  class="progress-bar"
                  max="100"
                  value={progressPercent(conversion.progress)}
                ></progress>
              {:else}
                <progress class="progress-bar"></progress>
              {/if}
            </div>
          {/if}
        </Section>
      {/if}

      <Section title="アプリについて">
        <div class="about">
          <Icon icon="kakiume-logo" size={40} class="about-logo" />
          <div class="setting-row-name">kakiume ツール</div>
        </div>
        <UpdateSettings {updater} appName="kakiume" notify={(text) => ui.toast(text)} />
      </Section>
    </div>
  </div>
</div>

<style>
  .settings-section-note {
    margin: 0 0 var(--space-1);
    font-size: var(--fs-xs);
    color: var(--text-muted);
  }
  .extra-dict-actions {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
