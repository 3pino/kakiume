<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '@3pino/ui-kit-web/Icon.svelte';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import { api, errorText, type Word } from '../lib/api';
  import { posLabels } from '../lib/start.svelte';

  // IME の Ctrl+F7 で開く、語を 1 つだけ登録する小さなウィンドウ。
  // 読みと表記（入力していたもの）が入った状態で出る。Enter で登録して閉じ、Esc で閉じる
  let { reading, surface }: { reading: string; surface: string } = $props();

  // svelte-ignore state_referenced_locally
  let word = $state<Word>({ reading, surface, pos: posLabels()[0], comment: '' });
  let error = $state<string | null>(null);
  let busy = $state(false);
  let readingInput: HTMLInputElement | undefined = $state();
  let surfaceInput: HTMLInputElement | undefined = $state();

  // 最初の空の欄にカーソルを置く。両方入っているときは表記
  onMount(() => (word.reading === '' ? readingInput : surfaceInput)?.focus());

  // 枠なしのウィンドウなので、高さは中身に合わせる（フォントや画面の拡大率で、固定の高さだと見切れる）
  let form: HTMLFormElement | undefined = $state();
  onMount(() => {
    if (!form) return;
    const fit = async () => {
      const { getCurrentWindow, LogicalSize } = await import('@tauri-apps/api/window');
      await getCurrentWindow().setSize(new LogicalSize(440, Math.ceil(form!.getBoundingClientRect().height)));
    };
    const observer = new ResizeObserver(() => void fit().catch(() => {}));
    observer.observe(form);
    return () => observer.disconnect();
  });

  async function submit() {
    if (busy) return;
    busy = true;
    try {
      await api.dictionaryRegister($state.snapshot(word));
      await api.quit();
    } catch (e) {
      error = errorText(e);
      busy = false;
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && void api.quit()} />

<form
  class="modal-form register"
  bind:this={form}
  onsubmit={(e) => {
    e.preventDefault();
    void submit();
  }}
>
  <h1 class="register-title" data-tauri-drag-region><Icon icon="kakiume-logo" size={22} />ユーザー辞書に登録</h1>
  <div class="field">
    <label class="field-label" for="register-reading">読み</label>
    <input id="register-reading" class="input" bind:this={readingInput} bind:value={word.reading} />
  </div>
  <div class="field">
    <label class="field-label" for="register-surface">表記</label>
    <input id="register-surface" class="input" bind:this={surfaceInput} bind:value={word.surface} />
  </div>
  <div class="field">
    <label class="field-label" for="register-pos">品詞</label>
    <select id="register-pos" class="select" bind:value={word.pos}>
      {#each posLabels() as label}<option value={label}>{label}</option>{/each}
    </select>
  </div>
  {#if error}
    <StatusLine kind="error">{error}</StatusLine>
  {:else}
    <p class="field-hint">読みはひらがなで入力します。Enter で登録、Esc で閉じます。</p>
  {/if}
  <div class="modal-actions">
    <Button onclick={() => api.quit()}>キャンセル</Button>
    <Button variant="primary" type="submit" disabled={busy}>登録</Button>
  </div>
</form>
