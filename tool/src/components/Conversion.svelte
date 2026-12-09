<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import Download from '@lucide/svelte/icons/download';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Save from '@lucide/svelte/icons/save';
  import Settings from '@lucide/svelte/icons/settings';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import PanelBar from '@3pino/ui-kit-web/PanelBar.svelte';
  import Section from '@3pino/ui-kit-web/Section.svelte';
  import SegmentedButton from '@3pino/ui-kit-web/SegmentedButton.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import Slider from '@3pino/ui-kit-web/Slider.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import TextInput from '@3pino/ui-kit-web/TextInput.svelte';
  import Toggle from '@3pino/ui-kit-web/Toggle.svelte';
  import { isTauri } from '@3pino/app-kit-web/core/platform';
  import type { ConversionProgress } from '../lib/api';
  import { conversion, formatProgress, progressPercent } from '../lib/conversion.svelte';
  import { loadStart } from '../lib/start.svelte';
  import { ui } from '../lib/ui.svelte';
  import CustomDictionaries from './CustomDictionaries.svelte';
  import ExtraDictionaries from './ExtraDictionaries.svelte';

  type Subpage = 'main' | 'extra' | 'custom';
  let { subpage = $bindable<Subpage>('main') }: { subpage?: Subpage } = $props();

  const BACKEND_OPTIONS = [
    { value: 'zenz', label: 'zenz' },
    { value: 'dictionary', label: '辞書のみ' },
  ] as const;

  const MODEL_VERSION_OPTIONS = [
    { value: 'v3.2', label: 'v3.2' },
  ] as const;

  $effect(() => {
    const text = conversion.notice;
    if (text !== '' && !conversion.saving && !conversion.installing) {
      conversion.notice = '';
      ui.toast(text);
    }
  });

  onMount(() => {
    void conversion.load(true);
    let off: (() => void) | undefined;
    if (isTauri()) {
      void listen<ConversionProgress>('kakiume://conversion-progress', (event) => {
        conversion.progress = event.payload;
      }).then((unlisten) => (off = unlisten));
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 's') {
        e.preventDefault();
        void save();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => {
      off?.();
      window.removeEventListener('keydown', onKeyDown);
    };
  });

  async function save() {
    if (await conversion.save()) {
      await loadStart();
    }
  }

  async function installMozc() {
    if (await conversion.installMozc()) {
      await loadStart();
    }
  }

  async function installZenz() {
    if (await conversion.installZenz('v3.2')) {
      await loadStart();
    }
  }

  function extraSummary(): string {
    const list = conversion.page?.extraDictionaries ?? [];
    const installed = list.filter((d) => d.installed).length;
    const enabled = list.filter((d) => d.installed && d.enabled).length;
    const pending = conversion.extraPendingCount;
    const base = `導入済み ${installed} 件・有効 ${enabled} 件`;
    return pending > 0 ? `${base}（未保存の変更 ${pending} 件）` : base;
  }

  function customSummary(): string {
    const list = conversion.page?.customDictionaries ?? [];
    const enabled = list.filter((d) => d.enabled).length;
    const pending = conversion.customPendingCount;
    const base = `custom-dictionaries/ 内の TSV 辞書（${list.length} 件・有効 ${enabled} 件）`;
    return pending > 0 ? `${base}・未保存の変更 ${pending} 件` : base;
  }

  function intInput(setter: (n: number) => void, value: string) {
    const parsed = Number(value);
    setter(value.trim() === '' ? Number.NaN : parsed);
  }
</script>

{#if subpage === 'extra'}
  <ExtraDictionaries onback={() => (subpage = 'main')} onsave={save} />
{:else if subpage === 'custom'}
  <CustomDictionaries onback={() => (subpage = 'main')} onsave={save} />
{:else}
<div class="page">
  <PanelBar>
    <h1 class="page-title">変換</h1>
    {#snippet actions()}
      <Button
        icon={RotateCcw}
        disabled={!conversion.draft || !!conversion.installing || conversion.saving}
        onclick={() => conversion.resetDefaults()}>既定値に戻す</Button
      >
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
        onclick={save}>{conversion.dirty ? '保存 *' : '保存'}</Button
      >
    {/snippet}
  </PanelBar>

  <div class="page-settings scroll">
    <div class="page-inner">
      {#if conversion.error || conversion.problem || (conversion.loaded && conversion.page && !conversion.page.editable)}
        <div class="conv-alerts">
          {#if conversion.error}
            <StatusLine kind="error">{conversion.error}</StatusLine>
          {/if}
          {#if conversion.problem}
            <StatusLine kind="error">{conversion.problem}</StatusLine>
          {/if}
          {#if conversion.loaded && conversion.page && !conversion.page.editable}
            <StatusLine kind="warn">
              設定ファイルが settings.jsonc ではないため、この画面からは保存できません。
            </StatusLine>
          {/if}
        </div>
      {/if}

      <Section title="辞書とモデル">
        <SettingRow
          name="Mozc 最新辞書（google/mozc）"
          description={conversion.page?.dictionaryPath
            ? conversion.page.dictionaryExists
              ? `現在: ${conversion.page.dictionaryPath}${conversion.page.dictionaryHasPos === false ? '（品詞表なし・再作成をおすすめ）' : ''}`
              : `設定先が見つかりません: ${conversion.page.dictionaryPath}`
            : '辞書が未配置です。google/mozc の最新データから dictionaries/mozc.kdict を生成して配置します。'}
        >
          {#snippet control()}
            <Button
              icon={Download}
              disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
              onclick={installMozc}
            >
              {conversion.installing === 'mozc'
                ? '導入中…'
                : conversion.page?.dictionaryExists
                  ? '最新に更新'
                  : '最新をインストール'}
            </Button>
          {/snippet}
        </SettingRow>

        <SettingRow
          name="zenz v3.2 モデル（GGUF）"
          description={conversion.page?.options.modelExists
            ? `現在: ${conversion.page.options.modelResolved}`
            : `未配置: ${conversion.page?.options.modelResolved ?? '~/.kakiume/models/'}`}
        >
          {#snippet control()}
            <Button
              icon={Download}
              disabled={!conversion.page?.editable || !!conversion.installing || conversion.saving}
              onclick={installZenz}
            >
              {conversion.installing === 'zenz'
                ? '取得中…'
                : conversion.page?.options.modelExists
                  ? '再取得'
                  : 'インストール'}
            </Button>
          {/snippet}
        </SettingRow>

        {#if conversion.installing && !conversion.saving}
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

        <SettingRow name="追加辞書" description={extraSummary()} onclick={() => (subpage = 'extra')}>
          {#snippet control()}
            <span class="settings-operation-icon" aria-hidden="true"><Settings size={18} /></span>
          {/snippet}
        </SettingRow>

        <SettingRow name="カスタム追加辞書" description={customSummary()} onclick={() => (subpage = 'custom')}>
          {#snippet control()}
            <span class="settings-operation-icon" aria-hidden="true"><Settings size={18} /></span>
          {/snippet}
        </SettingRow>

        {#if conversion.saving && conversion.installing}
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

      {#if conversion.draft}
        {@const d = conversion.draft}
        <Section title="変換方式・モデル">
          <SettingRow
            name="バックエンド"
            description="zenz はローカルのニューラル変換を併用し、辞書のみは辞書評価だけを使います。"
          >
            {#snippet control()}
              <SegmentedButton
                label="変換バックエンド"
                options={[...BACKEND_OPTIONS]}
                value={d.backend}
                onchange={(v) => (d.backend = v)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="モデルパス"
            description={d.modelExists
              ? `参照先: ${d.modelResolved}`
              : `見つかりません（辞書へフォールバック）: ${d.modelResolved}`}
          >
            {#snippet control()}
              <div class="conv-wide-input">
                <TextInput
                  bind:value={d.model}
                  placeholder="省略時: ~/.kakiume/models/zenz-v3.2-small-Q5_K_M.gguf"
                  aria-label="モデルパス"
                />
              </div>
            {/snippet}
          </SettingRow>

          <SettingRow
            name="モデル版"
            description="現在は v3.2 以降のみ対応しています（右文脈マーカーを利用）。"
          >
            {#snippet control()}
              <select
                class="select conv-select"
                aria-label="モデル版"
                value={d.modelVersion}
                disabled
              >
                {#each MODEL_VERSION_OPTIONS as option (option.value)}
                  <option value={option.value}>{option.label}</option>
                {/each}
              </select>
            {/snippet}
          </SettingRow>

          <SettingRow
            name="下書きを書き換える確信度の差（margin）"
            description="0〜100。0 で常に zenz を優先、大きくするほど辞書順位を保ちます（既定 1.0）。"
          >
            {#snippet control()}
              <input
                type="number"
                class="input conv-num"
                min="0"
                max="100"
                step="0.1"
                aria-label="確信度の差 margin"
                value={Number.isNaN(d.margin) ? '' : d.margin}
                oninput={(e) => intInput((n) => (d.margin = n), e.currentTarget.value)}
              />
            {/snippet}
          </SettingRow>
        </Section>

        <Section title="性能と候補">
          <SettingRow name="推論スレッド数" description="CPU 推論に使うスレッド数（1〜64、既定 2）。">
            {#snippet control()}
              <Slider
                label="推論スレッド数"
                min={1}
                max={64}
                step={1}
                value={Number.isInteger(d.threads) ? d.threads : 2}
                onchange={(v) => (d.threads = v)}
                oninput={(v) => (d.threads = v)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="GPU レイヤー数"
            description="GPU へ移す層数（0〜999。GPU 対応ビルド時のみ有効、既定 0）。"
          >
            {#snippet control()}
              <input
                type="number"
                class="input conv-num"
                min="0"
                max="999"
                step="1"
                aria-label="GPU レイヤー数"
                value={Number.isNaN(d.gpuLayers) ? '' : d.gpuLayers}
                oninput={(e) => intInput((n) => (d.gpuLayers = n), e.currentTarget.value)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="文節拡縮の修正反復数"
            description="文節を拡縮したときに先頭を決める最大反復数（1〜8、既定 2）。"
          >
            {#snippet control()}
              <Slider
                label="文節拡縮の修正反復数"
                min={1}
                max={8}
                step={1}
                value={Number.isInteger(d.inferenceLimit) ? d.inferenceLimit : 2}
                onchange={(v) => (d.inferenceLimit = v)}
                oninput={(v) => (d.inferenceLimit = v)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="最大候補数"
            description="1 文節に並べる候補の最大数（0〜10000、0 で上限なし、既定 0）。"
          >
            {#snippet control()}
              <input
                type="number"
                class="input conv-num"
                min="0"
                max="10000"
                step="1"
                aria-label="最大候補数"
                value={Number.isNaN(d.candidates) ? '' : d.candidates}
                oninput={(e) => intInput((n) => (d.candidates = n), e.currentTarget.value)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="ライブ変換の読み窓"
            description="入力中にモデルへ渡す末尾の文字数（0〜400、0 で読み全体、既定 15）。"
          >
            {#snippet control()}
              <input
                type="number"
                class="input conv-num"
                min="0"
                max="400"
                step="1"
                aria-label="ライブ変換の読み窓"
                value={Number.isNaN(d.liveWindow) ? '' : d.liveWindow}
                oninput={(e) => intInput((n) => (d.liveWindow = n), e.currentTarget.value)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="ライブ変換の左文脈"
            description="読み窓の左に渡す変換済み表記の文字数（0〜128、既定 15）。"
          >
            {#snippet control()}
              <input
                type="number"
                class="input conv-num"
                min="0"
                max="128"
                step="1"
                aria-label="ライブ変換の左文脈"
                value={Number.isNaN(d.liveContext) ? '' : d.liveContext}
                oninput={(e) => intInput((n) => (d.liveContext = n), e.currentTarget.value)}
              />
            {/snippet}
          </SettingRow>
        </Section>

        <Section title="候補の絞り込み">
          <SettingRow
            name="英語の辞書語を候補に出す"
            description="オフにすると「PC」「the」など英字を含む辞書の語を候補から除きます。"
          >
            {#snippet control()}
              <Toggle
                label="英語の辞書語を候補に出す"
                checked={d.english}
                onchange={(v) => (d.english = v)}
              />
            {/snippet}
          </SettingRow>

          <SettingRow
            name="数字を含む辞書語を候補に出す"
            description="オフにすると「1」「5回」などアラビア数字を含む辞書の語を除きます。"
          >
            {#snippet control()}
              <Toggle
                label="数字を含む辞書語を候補に出す"
                checked={d.numbers}
                onchange={(v) => (d.numbers = v)}
              />
            {/snippet}
          </SettingRow>
        </Section>
      {/if}
    </div>
  </div>
</div>
{/if}

<style>
  .settings-operation-icon {
    display: flex;
    color: var(--text-muted);
  }
  .conv-alerts {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-bottom: var(--space-4);
  }
  .conv-wide-input {
    width: 280px;
    max-width: 100%;
  }
  .conv-num {
    width: 96px;
    height: 32px;
    text-align: right;
  }
  .conv-select {
    width: 96px;
    height: 32px;
  }
</style>
