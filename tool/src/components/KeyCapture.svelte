<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '@3pino/ui-kit-web/Button.svelte';
  import Modal from '@3pino/ui-kit-web/Modal.svelte';
  import {
    appendKeys,
    dropLast,
    isCharacter,
    mixesSeparators,
    modifierOf,
    nextSep,
    parseKeys,
    selectableNames,
    SEP_LABEL,
    serializeKeys,
    showToken,
    tokenOf,
    type KeyName,
    type Keys,
  } from '../lib/keys';

  // キー列を、キーを押して入力するダイアログ。押したキーが順に並ぶ（文字は押した文字で決まる: Shift+2 で `@` なら `At`）。
  // 「続けて押す」「同時に押す」「この順に押す」は、キーのあいだの印を押して切り替える。
  let {
    value,
    names,
    onsave,
    oncancel,
  }: { value: string; names: KeyName[]; onsave: (text: string) => void; oncancel: () => void } = $props();

  // svelte-ignore state_referenced_locally
  let keys = $state<Keys>(parseKeys(value) ?? { tokens: [], seps: [] });
  /** いま押している修飾キー（押した順） */
  let held: string[] = [];
  /** 修飾キーを押しているあいだに、ほかのキーを押したか */
  let used = false;

  const mixed = $derived(mixesSeparators(keys));
  const empty = $derived(keys.tokens.length === 0);

  function add(group: string[]) {
    keys = appendKeys(keys, group);
  }

  function onKeyDown(e: KeyboardEvent) {
    // 押したキーは、ほかの操作（ダイアログを閉じる・フォーカスの移動）に渡さない
    e.preventDefault();
    e.stopPropagation();
    if (e.isComposing || e.keyCode === 229 || e.repeat) return;
    const modifier = modifierOf(e);
    if (modifier) {
      if (!held.includes(modifier)) held.push(modifier);
      return;
    }
    const token = tokenOf(e, names);
    if (!token) return;
    used = true;
    // 文字が出るキーでは Shift は文字に含まれている（`Shift>@` ではなく `At`）
    const modifiers = held.filter((m) => !(m === 'Shift' && isCharacter(token, names)));
    add([...modifiers, token]);
  }

  function onKeyUp(e: KeyboardEvent) {
    const modifier = modifierOf(e);
    if (!modifier) return;
    e.preventDefault();
    e.stopPropagation();
    // 修飾キーだけを押して離したときは、そのキーを入力にする
    if (held.length === 1 && held[0] === modifier && !used) add([modifier]);
    held = held.filter((m) => m !== modifier);
    if (held.length === 0) used = false;
  }

  const reset = () => {
    held = [];
    used = false;
  };

  onMount(() => {
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('keyup', onKeyUp, true);
    window.addEventListener('blur', reset);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('keyup', onKeyUp, true);
      window.removeEventListener('blur', reset);
    };
  });

  function cycle(at: number) {
    keys.seps[at] = nextSep(keys.seps[at]);
  }

  function addPicked(e: Event & { currentTarget: HTMLSelectElement }) {
    const select = e.currentTarget;
    if (select.value) add([select.value]);
    select.value = '';
  }
</script>

<Modal title="キーを入力" onclose={oncancel} width={480}>
  <p class="capture-help">入力したいキーを押してください。押したキーが順に並びます。</p>
  <div class="capture-keys" role="status" aria-live="polite">
    {#each keys.tokens as token, i}
      {#if i > 0}
        <button
          type="button"
          class="capture-sep"
          class:capture-sep-plain={keys.seps[i - 1] === ''}
          title={`${SEP_LABEL[keys.seps[i - 1]]}（押すと切り替え）`}
          aria-label={`${keys.tokens[i - 1]}と${token}: ${SEP_LABEL[keys.seps[i - 1]]}`}
          onclick={() => cycle(i - 1)}>{keys.seps[i - 1] || '·'}</button
        >
      {/if}
      <kbd class="kbd capture-key" title={token}>{showToken(token, names)}</kbd>
    {:else}
      <span class="capture-none">キーを押してください…</span>
    {/each}
  </div>
  <p class="capture-note">
    キーのあいだの印: <b>·</b> 続けて押す　<b>+</b> 同時に押す（順不同）　<b>&gt;</b> この順に押す（Shift&gt;Left など）
  </p>
  {#if mixed}
    <p class="capture-error">「続けて押す」と「同時に押す・この順に押す」は、同じキー列に混ぜられません。</p>
  {/if}
  <div class="capture-extra">
    <select class="select" onchange={addPicked} aria-label="押せないキーを足す">
      <option value="" selected>押せないキーを足す…</option>
      {#each selectableNames(names) as name}<option value={name}>{showToken(name, names)}（{name}）</option>{/each}
    </select>
    <Button disabled={empty} onclick={() => (keys = dropLast(keys))}>1つ戻す</Button>
    <Button disabled={empty} onclick={() => (keys = { tokens: [], seps: [] })}>クリア</Button>
  </div>
  <div class="modal-actions">
    <Button onclick={oncancel}>キャンセル</Button>
    <Button variant="primary" disabled={empty || mixed} onclick={() => onsave(serializeKeys(keys))}>決定</Button>
  </div>
</Modal>

<style>
  .capture-help,
  .capture-note {
    margin: 0 0 var(--space-4);
    color: var(--text-muted);
    font-size: var(--fs-sm);
  }
  .capture-error {
    margin: 0 0 var(--space-4);
    color: var(--danger, #e5484d);
    font-size: var(--fs-sm);
  }
  .capture-keys {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    min-height: 56px;
    padding: var(--space-4);
    margin-bottom: var(--space-4);
    border: 1px dashed var(--border);
    border-radius: var(--radius);
    background: var(--surface-2);
  }
  .capture-key {
    font-size: var(--fs-base);
    padding: var(--space-2) var(--space-4);
  }
  .capture-none {
    color: var(--text-muted);
  }
  .capture-sep {
    min-width: 20px;
    padding: 0 var(--space-1);
    background: none;
    border: none;
    border-radius: var(--radius-sm);
    color: var(--accent);
    font: inherit;
    font-weight: var(--fw-bold);
    cursor: pointer;
  }
  .capture-sep-plain {
    color: var(--text-muted);
  }
  .capture-sep:hover {
    background: var(--hover);
  }
  .capture-extra {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    align-items: center;
    margin-bottom: var(--space-5);
  }
  .capture-extra > .select {
    flex: 1;
    min-width: 0;
  }
</style>
