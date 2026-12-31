<script lang="ts">
  import { onMount, tick } from 'svelte';
  import CircleCheck from '@lucide/svelte/icons/circle-check';
  import Download from '@lucide/svelte/icons/download';
  import Keyboard from '@lucide/svelte/icons/keyboard';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import X from '@lucide/svelte/icons/x';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import IconButton from '@3pino/ui-kit-web/IconButton.svelte';
  import SettingRow from '@3pino/ui-kit-web/SettingRow.svelte';
  import StatusLine from '@3pino/ui-kit-web/StatusLine.svelte';
  import { api, errorText, type Layout } from '../lib/api';
  import { parseKeys, showToken, type KeyName } from '../lib/keys';
  import { defaultToggle, DOWNLOADS, onboarding, type Download as Task } from '../lib/onboarding.svelte';
  import KeyCapture from './KeyCapture.svelte';

  // 1 画面に 1 手順（Pinohub の初期設定と同じ形）。飛ばすと入力できなくなる手順に「スキップ」は無い
  type StepId = 'welcome' | 'layout' | 'fcitx' | 'dictionary' | 'toggle' | 'try';
  type Step = { id: StepId; title: string; auto?: boolean };

  const LAYOUTS: { value: Layout; label: string; example: string }[] = [
    { value: 'romaji', label: 'ローマ字', example: 'nihongo → にほんご' },
    { value: 'kana', label: 'かな', example: 'JIS かな配列' },
  ];

  const info = $derived(onboarding.info!);
  const ime = $derived(onboarding.ime!);
  const first = $derived(onboarding.mode === 'first');
  const steps: Step[] = $derived([
    { id: 'welcome', title: 'Kakiume' },
    { id: 'layout', title: '配列' },
    ...(onboarding.fcitxStep ? [{ id: 'fcitx', title: 'Fcitx 5', auto: true } satisfies Step] : []),
    { id: 'dictionary', title: '辞書', auto: true },
    ...(first && onboarding.englishKeyboard ? [{ id: 'toggle', title: '切り替えキー' } satisfies Step] : []),
    { id: 'try', title: '試し打ち' },
  ]);

  let step = $state(0);
  const current = $derived(steps[Math.min(step, steps.length - 1)]);
  const last = $derived(step >= steps.length - 1);

  const done = $derived.by(() => {
    switch (current.id) {
      case 'layout':
        return !first || onboarding.chosen;
      case 'fcitx':
        return !ime.fcitxDisabled;
      case 'dictionary':
        return !first || (info.dictionary && info.model);
      default:
        return true;
    }
  });

  // 表示中に済んだ手順は、少し待って次へ進む。開いたときに済んでいた手順（戻ったときも）は、「次へ」を押す
  let seenStep: StepId | null = null;
  let wasDone = false;
  $effect(() => {
    const d = done;
    const id = current.id;
    if (id !== seenStep) {
      seenStep = id;
      wasDone = d;
      return;
    }
    const advance = d && !wasDone && current.auto;
    wasDone = d;
    if (advance) {
      const at = step;
      const timer = setTimeout(() => {
        if (step === at && done) step = at + 1;
      }, 700);
      return () => clearTimeout(timer);
    }
  });

  // 手で設定した分を拾う
  onMount(() => {
    const timer = setInterval(() => {
      if ((current.id === 'fcitx' && ime.fcitxDisabled) || (current.id === 'try' && !ime.added)) void onboarding.refreshIme();
    }, 2000);
    return () => clearInterval(timer);
  });

  // ---- 切り替えキー ----
  let names = $state<KeyName[]>([]);
  let recording = $state(false);
  let toggleError = $state<string | null>(null);
  onMount(() => {
    void api.romajiKeyNames().then((found) => (names = found));
  });
  const toggle = $derived(info.toggle ?? defaultToggle(info.windows));
  function keyText(chord: string): string {
    const keys = parseKeys(chord);
    return keys ? keys.tokens.map((token) => showToken(token, names)).join(' + ') : chord;
  }
  const toggleText = $derived.by(() => {
    if (!onboarding.englishKeyboard) return '半角/全角';
    // もう一度開いたときに、選んだキーが分からなければ出さない（Windows の Alt + ` はいつも使える）
    if (first || info.toggle || info.windows) return keyText(toggle);
    return null;
  });

  async function chooseToggle(key: string): Promise<boolean> {
    toggleError = null;
    try {
      await onboarding.chooseToggle(key);
      return true;
    } catch (e) {
      toggleError = errorText(e);
      return false;
    }
  }

  // 初めての起動では、選ぶまでどちらも選ばれていない。もう一度開いたときは、今の配列を見せるだけ
  const selected = $derived(first && !onboarding.chosen ? null : info.layout);
  let layoutError = $state<string | null>(null);
  async function chooseLayout(layout: Layout) {
    layoutError = null;
    try {
      await onboarding.chooseLayout(layout);
    } catch (e) {
      layoutError = errorText(e);
    }
  }

  async function next() {
    // 選ばずに進むと、標準の切り替えキー。Windows の Alt + ` は、割り当てを書かなくても働く。
    // 書けないとき（理由は出ている）は、もう一度押すと進む
    if (current.id === 'toggle' && !info.windows && !info.toggle && !toggleError && !(await chooseToggle(toggle))) return;
    step += 1;
  }

  let finishError = $state<string | null>(null);
  async function finish() {
    finishError = null;
    try {
      await onboarding.finish();
    } catch (e) {
      finishError = errorText(e);
    }
  }

  let field = $state<HTMLTextAreaElement>();
  $effect(() => {
    if (current.id === 'try') void tick().then(() => field?.focus());
  });

  function percent(task: Task): number | null {
    const p = onboarding.progress;
    if (onboarding.downloading !== task || !p || p.task !== task || !p.total) return null;
    return Math.min(100, (p.current / p.total) * 100);
  }

  function status(task: Task): string {
    if (onboarding.installed(task)) return '導入済み';
    if (onboarding.downloading !== task) return first ? '待機中' : '未導入';
    const p = onboarding.progress;
    if (p?.task === task && p.stage !== 'download') return '作成中';
    if (p?.task === 'zenz' && task === 'zenz' && p.total) {
      return `${Math.floor(p.current / 1048576)} / ${Math.floor(p.total / 1048576)} MB`;
    }
    return 'ダウンロード中';
  }

  async function openImeSettings() {
    try {
      await api.imeSettings();
    } catch (e) {
      onboarding.addError = errorText(e);
    }
  }
</script>

<section class="onboarding" aria-label="初期設定">
  <header class="ob-head">
    <div class="ob-progress" aria-hidden="true">
      {#each steps as s, i (s.id)}
        <span class="ob-dot" class:ob-dot-on={i <= step}></span>
      {/each}
    </div>
    <div class="ob-title-row">
      <h1 class="page-title ob-title">{current.title}</h1>
      <span class="ob-count">{step + 1} / {steps.length}</span>
      {#if !first}
        <IconButton label="閉じる" icon={X} onclick={finish} />
      {/if}
    </div>
  </header>

  <div class="scroll ob-body">
    <div class="page-inner">
      {#if current.id === 'welcome'}
        <div class="ob-welcome">
          <img src="/icon.svg" alt="" width="96" height="96" />
          <p class="ob-lead">Kakiume へようこそ</p>
        </div>
      {:else if current.id === 'layout'}
        <div class="ob-layouts" role="radiogroup" aria-label="配列">
          {#each LAYOUTS as layout (layout.value)}
            <label class="ob-layout">
              <input
                type="radio"
                class="radio"
                name="layout"
                value={layout.value}
                aria-label={layout.label}
                checked={selected === layout.value}
                disabled={!first}
                onchange={() => chooseLayout(layout.value)}
              />
              <span>{layout.label}</span>
              <span class="ob-layout-example">{layout.example}</span>
            </label>
          {/each}
        </div>
        {#if layoutError}<StatusLine kind="error" class="ob-indent">{layoutError}</StatusLine>{/if}
      {:else if current.id === 'fcitx'}
        <div class="ob-rows">
          <SettingRow
            name="Fcitx 5"
            description={ime.fcitxDisabled ? '無効' : '有効'}
            icon={ime.fcitxDisabled ? Keyboard : CircleCheck}
            class={ime.fcitxDisabled ? '' : 'check-ok'}
            busy={onboarding.enabling}
          >
            {#snippet control()}
              {#if ime.fcitxDisabled}
                <Button variant="primary" disabled={onboarding.enabling} onclick={() => onboarding.enableFcitx()}>有効にする</Button>
              {/if}
            {/snippet}
          </SettingRow>
          {#if onboarding.enableError}<StatusLine kind="error" class="ob-indent">{onboarding.enableError}</StatusLine>{/if}
        </div>
      {:else if current.id === 'dictionary'}
        <div class="ob-rows">
          {#each DOWNLOADS as { task, name } (task)}
            {@const installed = onboarding.installed(task)}
            {@const at = percent(task)}
            <SettingRow
              {name}
              description={onboarding.errors[task] ? undefined : status(task)}
              icon={installed ? CircleCheck : Download}
              class={installed ? 'check-ok' : ''}
              busy={onboarding.downloading === task}
            >
              {#snippet control()}
                {#if onboarding.errors[task]}
                  <Button icon={RotateCcw} onclick={() => onboarding.download(task)}>再試行</Button>
                {/if}
              {/snippet}
            </SettingRow>
            {#if at !== null}<progress class="ob-bar ob-indent" max="100" value={at}></progress>{/if}
            {#if onboarding.errors[task]}<StatusLine kind="error" class="ob-indent">{onboarding.errors[task]}</StatusLine>{/if}
          {/each}
        </div>
      {:else if current.id === 'toggle'}
        <div class="ob-rows">
          <SettingRow name="日本語入力の切り替え" icon={Keyboard}>
            {#snippet control()}
              <kbd class="kbd">{keyText(toggle)}</kbd>
              <Button onclick={() => (recording = true)}>変更</Button>
            {/snippet}
          </SettingRow>
          {#if toggleError}<StatusLine kind="error" class="ob-indent">{toggleError}</StatusLine>{/if}
        </div>
      {:else if current.id === 'try'}
        <div>
          {#if !ime.added || onboarding.adding}
            <div class="ob-rows ob-before-try">
              <SettingRow name="Kakiume の追加" icon={Keyboard} busy={onboarding.adding}>
                {#snippet control()}
                  {#if !onboarding.adding}
                    {#if onboarding.addError}<Button onclick={openImeSettings}>設定を開く</Button>{/if}
                    <Button variant="primary" onclick={() => onboarding.addIme()}>
                      {onboarding.addError ? '再試行' : '追加する'}
                    </Button>
                  {/if}
                {/snippet}
              </SettingRow>
              {#if onboarding.addError}<StatusLine kind="error" class="ob-indent">{onboarding.addError}</StatusLine>{/if}
            </div>
          {/if}
          <textarea class="ob-try selectable" bind:this={field} aria-label="試し打ち" placeholder="きょうはいいてんき" rows="5" spellcheck="false"></textarea>
          <div class="ob-guide">
            {#if toggleText}<span><kbd class="kbd">{toggleText}</kbd>日本語入力</span>{/if}
            <span><kbd class="kbd">Space</kbd>変換</span>
            <span><kbd class="kbd">Enter</kbd>確定</span>
          </div>
        </div>
      {/if}
      {#if finishError}<StatusLine kind="error">{finishError}</StatusLine>{/if}
    </div>
  </div>

  <footer class="ob-foot">
    {#if step > 0}
      <Button onclick={() => (step -= 1)}>戻る</Button>
    {/if}
    <span class="ob-grow"></span>
    {#if last}
      <Button variant="primary" onclick={finish}>完了</Button>
    {:else}
      <Button variant="primary" disabled={!done} onclick={next}>次へ</Button>
    {/if}
  </footer>
</section>

{#if recording}
  <KeyCapture
    {names}
    onsave={(key) => {
      recording = false;
      if (key) void chooseToggle(key);
    }}
    oncancel={() => (recording = false)}
  />
{/if}

<style>
  .onboarding {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .ob-head,
  .ob-foot {
    width: 100%;
    max-width: 720px;
    margin: 0 auto;
    box-sizing: border-box;
    display: flex;
  }
  .ob-head {
    padding: var(--space-4) var(--space-7) var(--space-3);
    flex-direction: column;
    gap: var(--space-4);
  }
  .ob-progress {
    display: flex;
    gap: var(--space-2);
  }
  .ob-dot {
    flex: 1;
    height: 4px;
    border-radius: 2px;
    background: var(--border);
  }
  .ob-dot-on {
    background: var(--accent);
  }
  .ob-title-row {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    min-height: 36px;
  }
  .ob-title {
    flex: 1;
    margin: 0;
  }
  .ob-count {
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  /* 配列: 設定の行と同じように、印は他の画面のアイコンの位置、名前は行の文字の位置 */
  .ob-layouts {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .ob-layout {
    display: grid;
    grid-template-columns: var(--icon-lg) 6em minmax(0, 1fr);
    align-items: center;
    justify-items: start;
    column-gap: var(--space-6);
    min-height: 44px;
    margin: 0 calc(var(--space-5) * -1);
    padding: 0 var(--space-5);
    border-radius: var(--radius-sm);
    font-size: var(--fs-base);
    cursor: pointer;
  }
  .ob-layout:hover:not(:has(:disabled)) {
    background: var(--hover);
  }
  .ob-layout:has(:disabled) {
    cursor: default;
  }
  .ob-layout .radio {
    justify-self: center;
  }
  .ob-layout-example {
    color: var(--text-muted);
  }
  /* 画面の題が名前になるので小見出し（Section）は置かず、全部の画面で左右の端と始まる高さをそろえる */
  .ob-rows {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }
  .ob-before-try {
    margin-bottom: var(--space-7);
  }
  /* 行の下の棒とエラーは、行の文字の位置から */
  .onboarding :global(.ob-indent) {
    margin-left: calc(var(--icon-lg) + var(--space-6));
  }
  .ob-body {
    flex: 1;
    min-height: 0;
  }
  .ob-foot {
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-7) var(--space-6);
  }
  .ob-grow {
    flex: 1;
  }
  .ob-welcome {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-6);
    padding-top: 15vh;
  }
  .ob-lead {
    margin: 0;
    font-size: var(--fs-lg);
    font-weight: var(--fw-bold);
  }
  .ob-bar {
    /* progress の標準の幅（10em）を外して、行の幅いっぱいに */
    width: auto;
    height: 6px;
    margin: calc(var(--space-2) * -1) 0 0;
    accent-color: var(--accent);
  }
  .ob-try {
    display: block;
    width: 100%;
    box-sizing: border-box;
    resize: none;
    padding: var(--space-6);
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font: inherit;
    font-size: var(--fs-lg);
    line-height: 1.7;
  }
  .ob-guide {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4) var(--space-7);
    margin-top: var(--space-6);
    font-size: var(--fs-sm);
  }
  .ob-guide span {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
</style>
