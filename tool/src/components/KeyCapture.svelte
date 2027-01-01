<script lang="ts">
  import KeyRecordDialog from '@3pino/app-kit-web/settings/KeyRecordDialog.svelte';
  import { tooltip } from '@3pino/ui-kit-web/tooltip';
  import {
    appendKeys,
    KeyRecorder,
    modifierOf,
    selectableNames,
    SEP_LABEL,
    serializeKeys,
    showToken,
    toggleSep,
    unwritableKey,
    tokenOf,
    type KeyName,
    type Keys,
  } from '../lib/keys';

  // キー列を、キーを押して入力するダイアログ。開いたときは空欄で、押したキーが順に並ぶ（文字は押した文字で決まる: Shift+2 で `@` なら `At`）。
  // 「続けて押す」（`→`）と「この順に押す」（`>`）は押し方で決まる。`>` は押すと `+`（同時に押す・順不同）に切り替わる。
  let {
    names,
    onsave,
    oncancel,
  }: { names: KeyName[]; onsave: (text: string) => void; oncancel: () => void } = $props();

  let keys = $state<Keys>({ tokens: [], seps: [] });
  const recorder = new KeyRecorder();

  const unwritable = $derived(unwritableKey(keys));

  function add(group: string[]) {
    keys = appendKeys(keys, group);
  }

  function clear() {
    keys = { tokens: [], seps: [] };
    recorder.reset();
  }

  /** 押したときと離したときで同じになる、物理キーの印 */
  const physical = (e: KeyboardEvent) => (e.code && e.code !== 'Unidentified' ? e.code : e.key);

  function press(e: KeyboardEvent) {
    const token = modifierOf(e) ?? tokenOf(e, names);
    if (token) recorder.press(physical(e), token, names);
  }

  function release(e: KeyboardEvent) {
    const group = recorder.release(physical(e), names);
    if (group) add(group);
  }

  function toggle(at: number) {
    keys.seps[at] = toggleSep(keys.seps[at]);
  }

  function addPicked(e: Event & { currentTarget: HTMLSelectElement }) {
    const select = e.currentTarget;
    if (select.value) add([select.value]);
    select.value = '';
  }
</script>

<KeyRecordDialog
  title="キーを記録"
  empty={keys.tokens.length === 0}
  blocked={unwritable !== null}
  onkeydown={press}
  onkeyup={release}
  onblur={() => recorder.reset()}
  onfinish={() => onsave(serializeKeys(keys))}
  {oncancel}
  onreset={clear}
>
  {#each keys.tokens as token, i}
    {#if i > 0}
      {@const sep = keys.seps[i - 1]}
      {#if sep === ''}
        <span class="capture-sep-plain" {@attach tooltip(SEP_LABEL[sep])}>→</span>
      {:else}
        <button
          type="button"
          class="capture-sep"
          {@attach tooltip(SEP_LABEL[sep])}
          aria-label={`${keys.tokens[i - 1]}と${token}: ${SEP_LABEL[sep]}`}
          onclick={() => toggle(i - 1)}>{sep}</button
        >
      {/if}
    {/if}
    <kbd class="kbd" {@attach tooltip(token)}>{showToken(token, names)}</kbd>
  {/each}
  {#snippet extra()}
    {#if unwritable !== null}
      <p class="capture-error">{unwritable} は、続けて押す並びに入れられません。</p>
    {/if}
    <select class="select capture-pick" onchange={addPicked} aria-label="押せないキーを足す">
      <option value="" selected>押せないキーを足す…</option>
      {#each selectableNames(names) as name}<option value={name}>{showToken(name, names)}（{name}）</option>{/each}
    </select>
  {/snippet}
</KeyRecordDialog>

<style>
  .capture-error {
    margin: var(--space-3) 0 0;
    color: var(--danger, #e5484d);
    font-size: var(--fs-sm);
  }
  /* 押して切り替えられる印（`>`・`+`）は枠のあるボタン、続けて押す印はただの文字 */
  .capture-sep {
    min-width: 28px;
    padding: var(--space-1) var(--space-2);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    color: var(--accent);
    font: inherit;
    font-weight: var(--fw-bold);
    cursor: pointer;
  }
  .capture-sep:hover {
    background: var(--hover);
  }
  .capture-sep-plain {
    color: var(--text-muted);
  }
  .capture-pick {
    width: 100%;
    margin-top: var(--space-3);
  }
</style>
