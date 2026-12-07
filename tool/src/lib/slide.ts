import { cubicOut } from 'svelte/easing';
import type { TransitionConfig } from 'svelte/transition';

const MIN_VISIBLE_SPAN = 120;

/**
 * スクロール領域の下端より先まである長い本体をそのまま高さアニメーションすると、
 * 大半の時間が画面外の変化に使われて画面内では一瞬で切り替わったように見える。
 * 実際に画面内に見えている高さ（下限あり）までに抑えてから開閉する。
 */
export function slideTargetHeight(
  fullHeight: number,
  scrollerBottom: number | null,
  nodeTop: number | null,
  minVisible = MIN_VISIBLE_SPAN,
): number {
  if (fullHeight <= 0) return 0;
  if (scrollerBottom === null || nodeTop === null) return fullHeight;
  const visibleSpan = Math.max(0, scrollerBottom - nodeTop);
  return Math.min(fullHeight, Math.max(visibleSpan, minVisible));
}

export function slideDuration(height: number): number {
  if (height <= 0) return 0;
  return Math.round(Math.min(260, Math.max(160, height * 0.45)));
}

export function visibleSlide(
  node: Element,
  { enabled = true }: { enabled?: boolean } = {},
): TransitionConfig {
  if (!enabled) return { duration: 0 };
  const style = getComputedStyle(node);
  const fullHeight = parseFloat(style.height) || 0;
  const opacity = +style.opacity;
  const scroller = node.closest('.scroll');
  const height = slideTargetHeight(
    fullHeight,
    scroller ? scroller.getBoundingClientRect().bottom : null,
    scroller ? node.getBoundingClientRect().top : null,
  );
  const duration = slideDuration(height);
  if (duration === 0) return { duration: 0 };

  return {
    duration,
    easing: cubicOut,
    css: (t) =>
      `overflow: hidden; opacity: ${Math.min(t * 20, 1) * opacity}; height: ${t * height}px; min-height: 0;`,
  };
}
