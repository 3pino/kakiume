<script lang="ts">
  import { onMount } from 'svelte';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import FilePlus from '@lucide/svelte/icons/file-plus';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Upload from '@lucide/svelte/icons/upload';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import Toggle from '@3pino/ui-kit-web/Toggle.svelte';
  import { isTauri } from '@3pino/app-kit-web/core/platform';
  import { api, errorText, type CustomTsvInput } from '../lib/api';
  import { conversion } from '../lib/conversion.svelte';
  import { ui } from '../lib/ui.svelte';

  type Props = {
    onback: () => void;
    onsave: () => Promise<void>;
  };

  let { onback, onsave }: Props = $props();

  let fileInput: HTMLInputElement | undefined = $state();
  let dragging = $state(false);

  type RowItem = {
    name: string;
    relativePath: string;
    resolvedPath: string;
    existsOnDisk: boolean;
    serverEnabled: boolean;
    pendingAdd?: { entries: number };
    pendingRemove: boolean;
  };

  const rows: RowItem[] = $derived.by(() => {
    const existing = conversion.page?.customDictionaries ?? [];
    const byName = new Map<string, RowItem>();
    for (const item of existing) {
      const pending = conversion.pendingCustomAdds[item.name];
      byName.set(item.name, {
        name: item.name,
        relativePath: item.relativePath,
        resolvedPath: item.resolvedPath,
        existsOnDisk: true,
        serverEnabled: item.enabled,
        pendingAdd: pending ? { entries: pending.entries } : undefined,
        pendingRemove: item.name in conversion.pendingCustomRemovals,
      });
    }
    for (const pending of Object.values(conversion.pendingCustomAdds)) {
      if (!byName.has(pending.name)) {
        byName.set(pending.name, {
          name: pending.name,
          relativePath: `custom-dictionaries/${pending.name}`,
          resolvedPath: pending.path ?? pending.name,
          existsOnDisk: false,
          serverEnabled: true,
          pendingAdd: { entries: pending.entries },
          pendingRemove: false,
        });
      }
    }
    return [...byName.values()].sort((a, b) => a.name.localeCompare(b.name));
  });

  function describe(row: RowItem): string {
    if (row.pendingRemove) {
      return `保存後に削除予定（${row.resolvedPath}）`;
    }
    if (row.pendingAdd) {
      const label = row.existsOnDisk ? '上書き予定' : '追加予定';
      const enabled = conversion.effectiveEnabled(row.relativePath, true, true);
      return `保存後に${label}（${row.pendingAdd.entries} 語・${enabled ? '有効' : '無効'}）`;
    }
    const enabled = conversion.effectiveEnabled(row.relativePath, row.serverEnabled);
    const pendingTag = row.relativePath in conversion.pendingEnabled ? '・変更あり' : '';
    return `${enabled ? '有効' : '無効'}${pendingTag}: ${row.resolvedPath}`;
  }

  onMount(() => {
    let offDrop: (() => void) | undefined;
    if (isTauri()) {
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          if (event.payload.type === 'enter' || event.payload.type === 'over') {
            dragging = true;
          } else if (event.payload.type === 'leave') {
            dragging = false;
          } else if (event.payload.type === 'drop') {
            dragging = false;
            const inputs: CustomTsvInput[] = event.payload.paths.map((path) => ({ path }));
            if (inputs.length > 0) {
              void conversion.stageCustomFiles(inputs);
            }
          }
        })
        .then((unlisten) => (offDrop = unlisten));
    }
    const onFocus = () => {
      if (!conversion.saving && !conversion.installing) {
        void conversion.load(true);
      }
    };
    window.addEventListener('focus', onFocus);
    return () => {
      offDrop?.();
      window.removeEventListener('focus', onFocus);
    };
  });

  async function stageBrowserFiles(files: FileList | null) {
    if (!files || files.length === 0) return;
    const inputs: CustomTsvInput[] = [];
    for (const file of files) {
      inputs.push({ name: file.name, content: await file.text() });
    }
    await conversion.stageCustomFiles(inputs);
  }

  async function onPickFiles(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    await stageBrowserFiles(input.files);
    input.value = '';
  }

  async function onDomDrop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    if (!isTauri()) {
      await stageBrowserFiles(e.dataTransfer?.files ?? null);
    }
  }

  async function openFolder() {
    try {
      await api.conversionOpenCustomDictionariesFolder();
    } catch (e) {
      ui.toast(errorText(e), 'error');
    }
  }
</script>

<div class="page">
  <PanelBar>
    <div class="subpage-title">
      <IconButton label="戻る" title="戻る" onclick={onback}>
        <ArrowLeft size={20} />
      </IconButton>
      <h1 class="page-title">カスタム追加辞書</h1>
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
      {#if conversion.error || (conversion.loaded && conversion.page && !conversion.page.editable)}
        <div class="conv-alerts">
          {#if conversion.error}
            <StatusLine kind="error">{conversion.error}</StatusLine>
          {/if}
          {#if conversion.loaded && conversion.page && !conversion.page.editable}
            <StatusLine kind="warn">
              設定ファイルが settings.jsonc ではないため、この画面からは保存できません。
            </StatusLine>
          {/if}
        </div>
      {/if}

      <Section title="TSV 辞書の追加・管理">
        <SettingRow
          name="カスタム辞書フォルダー"
          description={conversion.page?.customDictionariesDir ?? 'custom-dictionaries/'}
        >
          {#snippet control()}
            <div class="custom-actions">
              <Button
                icon={FilePlus}
                disabled={!conversion.page?.editable || conversion.saving || !!conversion.installing}
                onclick={() => fileInput?.click()}
              >
                TSV を追加
              </Button>
              <Button icon={FolderOpen} onclick={openFolder}>フォルダーを開く</Button>
              <Button
                variant="ghost"
                icon={RefreshCw}
                disabled={conversion.saving || !!conversion.installing}
                onclick={() => conversion.load(true)}
              >
                再読み込み
              </Button>
            </div>
          {/snippet}
        </SettingRow>

        <input
          bind:this={fileInput}
          class="hidden-file"
          type="file"
          multiple
          accept=".tsv,text/tab-separated-values"
          onchange={onPickFiles}
        />

        <div
          class="drop-zone"
          class:dragging
          role="region"
          aria-label="TSV ファイルをドラッグ＆ドロップ"
          ondragover={(e) => {
            e.preventDefault();
            dragging = true;
          }}
          ondragleave={() => (dragging = false)}
          ondrop={onDomDrop}
        >
          <Upload size={20} />
          <span>ここに .tsv ファイルをドラッグ＆ドロップ（または「TSV を追加」）</span>
        </div>

        <p class="section-note">
          対応形式（UTF-8）: 2列（読み・表記）／3列以上（読み・表記・品詞）／5列（Mozc 形式）。追加・削除・有効／無効の変更は「保存」を押すと反映されます。
        </p>
      </Section>

      <Section title="登録されているカスタム辞書（custom-dictionaries/）">
        {#if rows.length === 0}
          <p class="empty-list">
            カスタム辞書はまだありません。TSV ファイルを追加するか、フォルダーに配置してください。
          </p>
        {:else}
          {#each rows as row (row.name)}
            {@const baseline = row.pendingAdd ? true : row.serverEnabled}
            {@const enabled = conversion.effectiveEnabled(row.relativePath, row.serverEnabled, baseline)}
            <SettingRow name={row.name} description={describe(row)}>
              {#snippet control()}
                <div class="custom-actions">
                  {#if !row.pendingRemove}
                    <Toggle
                      checked={enabled}
                      label={`${row.name} を有効にする`}
                      disabled={!conversion.page?.editable || conversion.saving || !!conversion.installing}
                      onchange={(v) => conversion.stageDictionaryEnabled(row.relativePath, baseline, v)}
                    />
                  {/if}
                  {#if row.pendingRemove}
                    <Button
                      variant="ghost"
                      icon={Undo2}
                      disabled={!conversion.page?.editable || conversion.saving || !!conversion.installing}
                      onclick={() => conversion.undoCustomRemove(row.name)}
                    >
                      削除を取り消す
                    </Button>
                  {:else}
                    <Button
                      variant="ghost"
                      icon={row.pendingAdd ? Undo2 : Trash2}
                      disabled={!conversion.page?.editable || conversion.saving || !!conversion.installing}
                      onclick={() => conversion.stageCustomRemove(row.name, row.existsOnDisk)}
                    >
                      {row.pendingAdd ? (row.existsOnDisk ? '上書き取消' : '追加取消') : '削除'}
                    </Button>
                  {/if}
                </div>
              {/snippet}
            </SettingRow>
          {/each}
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
  .custom-actions {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
    justify-content: flex-end;
  }
  .hidden-file {
    display: none;
  }
  .drop-zone {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-3);
    padding: var(--space-5);
    border: 2px dashed var(--border);
    border-radius: var(--radius-md, 8px);
    color: var(--text-muted);
    font-size: var(--fs-sm);
    background: var(--surface-2);
    transition: border-color 120ms ease, color 120ms ease, background 120ms ease;
  }
  .drop-zone.dragging {
    border-color: var(--accent);
    color: var(--accent);
    background: var(--hover);
  }
  .section-note {
    margin: 0;
    font-size: var(--fs-xs);
    color: var(--text-muted);
  }
  .empty-list {
    margin: var(--space-3) 0;
    font-size: var(--fs-sm);
    color: var(--text-muted);
  }
</style>
