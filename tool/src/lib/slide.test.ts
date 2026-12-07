import { describe, expect, it } from 'vitest';
import { slideDuration, slideTargetHeight } from './slide';

describe('折りたたみのスライド幅計算', () => {
  it('画面内に収まる高さはその高さのままアニメーションする', () => {
    expect(slideTargetHeight(220, 800, 300)).toBe(220);
  });

  it('画面下端を越える長い本体は見えている高さまでに抑える', () => {
    expect(slideTargetHeight(3000, 800, 300)).toBe(500);
    expect(slideDuration(500)).toBe(225);
    expect(slideDuration(3000)).toBe(260);
    expect(slideDuration(100)).toBe(160);
  });

  it('見出しが画面下端付近でも最小幅を下回らずアニメーションする', () => {
    expect(slideTargetHeight(2000, 800, 780)).toBe(120);
    expect(slideTargetHeight(40, 800, 780)).toBe(40);
  });

  it('スクロールコンテナ外では元の高さをそのまま使う', () => {
    expect(slideTargetHeight(1500, null, null)).toBe(1500);
  });
});
