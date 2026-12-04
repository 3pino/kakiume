<script lang="ts">
  import { onMount } from 'svelte';
  import { getVersion } from '@tauri-apps/api/app';
  import FileText from '@lucide/svelte/icons/file-text';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import Monitor from '@lucide/svelte/icons/monitor';
  import Moon from '@lucide/svelte/icons/moon';
  import Sun from '@lucide/svelte/icons/sun';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import Icon from '@3pino/ui-kit-web/Icon.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import SegmentedButton from '@3pino/ui-kit-web/SegmentedButton.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import { api, errorText } from '../lib/api';
  import { paths } from '../lib/start.svelte';
  import { theme, type ThemePref } from '../lib/theme.svelte';
  import { ui } from '../lib/ui.svelte';

  const found = paths();
  const none = '（無効）';
  let version = $state('');
  let themePref = $state<ThemePref>(theme.pref);

  onMount(() => void getVersion().then((v) => (version = v)));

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
        <SettingRow name="テーマ" description="「自動」はシステムの設定に合わせます。">
          {#snippet control()}
            <SegmentedButton
              label="テーマ"
              bind:value={themePref}
              options={[
                { value: 'system', label: '自動', icon: Monitor },
                { value: 'light', label: 'ライト', icon: Sun },
                { value: 'dark', label: 'ダーク', icon: Moon },
              ]}
              onchange={(pref) => theme.set(pref)}
            />
          {/snippet}
        </SettingRow>
      </Section>

      <Section title="ファイル">
        {#if found?.error}
          <StatusLine kind="error">読み込みエラー: {found.error}</StatusLine>
        {/if}
        <SettingRow name="設定ファイル" description={found?.settings ?? none} />
        <SettingRow name="学習履歴" description={found?.learning ?? none} />
        <SettingRow name="ユーザー辞書" description={found?.userDictionary ?? none} />
        <SettingRow name="辞書" description={found?.dictionary ?? none} />
        <SettingRow name="設定フォルダー" description="設定・学習履歴・ユーザー辞書の置き場所">
          {#snippet control()}
            <Button icon={FolderOpen} disabled={!found?.settings} onclick={() => open('folder')}>開く</Button>
          {/snippet}
        </SettingRow>
        <SettingRow name="settings.lua" description="設定の変更は settings.lua を編集してください。変更は入力中のアプリを再起動すると反映されます。">
          {#snippet control()}
            <Button icon={FileText} disabled={!found?.settings} onclick={() => open('file')}>開く</Button>
          {/snippet}
        </SettingRow>
      </Section>

      <Section title="このツールについて">
        <div class="about">
          <Icon icon="kakiume-logo" size={40} class="about-logo" />
          <div>
            <div class="setting-row-name">kakiume ツール</div>
            <div class="muted">{version ? `バージョン ${version}` : ''}</div>
          </div>
        </div>
      </Section>
    </div>
  </div>
</div>
