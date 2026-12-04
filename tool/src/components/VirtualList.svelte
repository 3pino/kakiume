<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';

  // 行の高さが一定のリスト。見えている行（と前後の少し）だけを描く（履歴・辞書は数千行になりうる）。
  let {
    items,
    rowHeight,
    key,
    row,
    overscan = 8,
  }: {
    items: readonly T[];
    rowHeight: number;
    key: (item: T) => string | number;
    row: Snippet<[T]>;
    overscan?: number;
  } = $props();

  let scroller: HTMLDivElement | undefined = $state();
  let top = $state(0);
  let height = $state(480);

  const first = $derived(Math.max(0, Math.floor(top / rowHeight) - overscan));
  const last = $derived(Math.min(items.length, Math.ceil((top + height) / rowHeight) + overscan));
  const shown = $derived(items.slice(first, last));

  /** 末尾の行まで動かす（追加した行を見せる） */
  export function scrollToEnd(): void {
    if (scroller) scroller.scrollTop = items.length * rowHeight;
  }
</script>

<div class="virtual-list scroll" bind:this={scroller} bind:clientHeight={height} onscroll={(e) => (top = e.currentTarget.scrollTop)}>
  <div class="virtual-list-space" style:height="{items.length * rowHeight}px">
    <div class="virtual-list-rows" style:transform="translateY({first * rowHeight}px)">
      {#each shown as item (key(item))}
        <div class="virtual-list-row" style:height="{rowHeight}px">{@render row(item)}</div>
      {/each}
    </div>
  </div>
</div>

<style>
  .virtual-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .virtual-list-space {
    position: relative;
  }
  .virtual-list-rows {
    position: absolute;
    inset: 0 0 auto 0;
  }
  .virtual-list-row {
    border-bottom: 1px solid var(--border);
  }
</style>
