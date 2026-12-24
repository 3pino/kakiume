<script lang="ts">
  import Copy from '@lucide/svelte/icons/copy';
  import Download from '@lucide/svelte/icons/download';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import { copyText } from '@3pino/app-kit-web/core/clipboard';
  import { api, errorText } from '../lib/api';
  import { ui } from '../lib/ui.svelte';

  let busy = $state(false);

  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    try {
      await action();
    } catch (e) {
      ui.toast(`ログを書き出せませんでした: ${errorText(e)}`, 'error');
    } finally {
      busy = false;
    }
  }

  function save() {
    void run(async () => {
      const saved = await api.diagExport();
      await api.diagOpenExport(saved.path).catch((e) => ui.toast(`保存フォルダを開けませんでした: ${errorText(e)}`, 'error'));
      ui.toast(`${saved.name} を保存しました`, 'info', {
        label: '開く',
        run: () => void api.diagOpenExport(saved.path).catch((e) => ui.toast(errorText(e), 'error')),
      });
    });
  }

  function copy() {
    void run(async () => {
      const text = await api.diagBuildReport();
      const ok = await copyText(text);
      ui.toast(ok ? 'ログをコピーしました' : 'コピーできませんでした', ok ? 'info' : 'error');
    });
  }

  async function clear() {
    if (busy) return;
    const ok = await ui.confirm({
      title: '診断ログを削除しますか？',
      body: 'これまでの記録を削除します。不具合の再現前に削除すると、送るログが短くなります。',
      okLabel: '削除',
    });
    if (!ok) return;
    busy = true;
    try {
      await api.diagClear();
      ui.toast('診断ログを削除しました');
    } catch (e) {
      ui.toast(`削除できませんでした: ${errorText(e)}`, 'error');
    } finally {
      busy = false;
    }
  }
</script>

<SettingRow name="ログ">
  {#snippet control()}
    <div class="diagnostics-actions">
      <Button class="diagnostics-send" variant="primary" icon={Download} disabled={busy} onclick={save}>保存</Button>
      <Button class="diagnostics-copy" icon={Copy} disabled={busy} onclick={copy}>コピー</Button>
      <IconButton class="diagnostics-clear" label="ログを消去" icon={Trash2} iconSize={15} disabled={busy} onclick={() => void clear()} />
    </div>
  {/snippet}
</SettingRow>

<style>
  .diagnostics-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-4);
  }
</style>
