<script lang="ts">
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import Download from '@lucide/svelte/icons/download';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import Toggle from '@3pino/ui-kit-web/Toggle.svelte';
  import type { ExtraDictionary } from '../lib/api';
  import { conversion, formatProgress, progressPercent } from '../lib/conversion.svelte';

  type Props = {
    onback: () => void;
    onsave: () => Promise<void>;
  };

  let { onback, onsave }: Props = $props();

  function describe(dict: ExtraDictionary): string {
    const action = conversion.pendingExtraAction(dict.id);
    if (action === 'install') {
      return `${dict.description}（保存後に${dict.installed ? '再取得' : 'インストール'}予定）`;
    }
    if (action === 'remove') {
      return `${dict.description}（保存後に削除予定）`;
    }
    if (!dict.installed) return dict.description;
    const enabled = conversion.effectiveEnabled(dict.relativePath, dict.enabled);
    const pendingTag = dict.relativePath in conversion.pendingEnabled ? '・変更あり' : '';
    return `${dict.description}（導入済み・${enabled ? '有効' : '無効'}${pendingTag}: ${dict.resolvedPath}）`;
  }
</script>

<div class="page">
  <PanelBar>
    <div class="subpage-title">
      <IconButton label="戻る" title="戻る" onclick={onback}>
        <ArrowLeft size={20} />
      </IconButton>
      <h1 class="page-title">追加辞書</h1>
    </div>
    {#snippet actions()}
      <Button
        icon={RotateCcw}
        disabled={!conversion.dirty || conversion.saving || !!conversion.installing}
        onclick={() => conversion.discard()}>変更を破棄</Button
      >
      <Button
        variant="primary"
        icon={Save}
        disabled={
          !conversion.dirty ||
          !conversion.page?.editable ||
          conversion.problem !== null ||
          conversion.saving ||
          !!conversion.installing
        }
        onclick={onsave}>{conversion.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  <div class="page-settings scroll">
    <div class="page-inner">
      {#if conversion.error || (conversion.loaded && conversion.page && !conversion.page.editable) || (conversion.page && !conversion.page.dictionaryExists)}
        <div class="conv-alerts">
          {#if conversion.error}
            <StatusLine kind="error">{conversion.error}</StatusLine>
          {/if}
          {#if conversion.loaded && conversion.page && !conversion.page.editable}
            <StatusLine kind="warn">
              設定ファイルが settings.jsonc ではないため、この画面からは保存できません。
            </StatusLine>
          {:else if conversion.page && !conversion.page.dictionaryExists}
            <StatusLine kind="muted">
              先に「変換」画面で「Mozc 最新辞書」をインストールすると追加辞書を導入できます。
            </StatusLine>
          {/if}
        </div>
      {/if}

      <Section title="追加辞書（dictionaries/）">
        <p class="section-note">
          インストール・再取得・削除・有効／無効の切り替えは、右上の「保存」を押すと反映されます。
        </p>

        {#each conversion.page?.extraDictionaries ?? [] as dict (dict.id)}
          {@const action = conversion.pendingExtraAction(dict.id)}
          {@const willExist = conversion.effectiveExtraInstalled(dict)}
          {@const baseline = action === 'install' ? true : dict.enabled}
          {@const enabled = conversion.effectiveEnabled(dict.relativePath, dict.enabled, baseline)}
          <SettingRow name={dict.name} description={describe(dict)}>
            {#snippet control()}
              <div class="extra-dict-actions">
                {#if willExist}
                  <Toggle
                    checked={enabled}
                    label={`${dict.name} を有効にする`}
                    disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                    onchange={(v) => conversion.stageDictionaryEnabled(dict.relativePath, baseline, v)}
                  />
                {/if}
                {#if action === 'install'}
                  <Button
                    icon={Undo2}
                    disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                    onclick={() => conversion.stageExtraAction(dict, null)}
                  >
                    予定を取り消す
                  </Button>
                {:else if action !== 'remove'}
                  <Button
                    icon={Download}
                    disabled={
                      !conversion.page?.editable ||
                      !conversion.page?.dictionaryExists ||
                      !!conversion.installing ||
                      conversion.saving
                    }
                    onclick={() => conversion.stageExtraAction(dict, 'install')}
                  >
                    {dict.installed ? '再取得' : 'インストール'}
                  </Button>
                {/if}
                {#if action === 'remove'}
                  <Button
                    variant="ghost"
                    icon={Undo2}
                    disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                    onclick={() => conversion.stageExtraAction(dict, null)}
                  >
                    削除を取り消す
                  </Button>
                {:else if dict.installed}
                  <Button
                    variant="ghost"
                    icon={Trash2}
                    disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
                    onclick={() => conversion.stageExtraAction(dict, 'remove')}
                  >
                    削除
                  </Button>
                {/if}
              </div>
            {/snippet}
          </SettingRow>
        {/each}

        {#if conversion.installing}
          <div class="progress-box">
            <div class="progress-text">
              {conversion.progress
                ? formatProgress(conversion.progress)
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
    </div>
  </div>
</div>

<style>
  .subpage-title {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .conv-alerts {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-bottom: var(--space-4);
  }
  .section-note {
    margin: 0 0 var(--space-2);
    font-size: var(--fs-xs);
    color: var(--text-muted);
  }
  .extra-dict-actions {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
    justify-content: flex-end;
  }
</style>
