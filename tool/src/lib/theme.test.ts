import { describe, expect, it } from 'vitest';
import { parseTheme } from './theme.svelte';

describe('parseTheme', () => {
  it('3 つの選びだけを受け取り、ほかは「システムに合わせる」にする', () => {
    expect(parseTheme('light')).toBe('light');
    expect(parseTheme('dark')).toBe('dark');
    expect(parseTheme('system')).toBe('system');
    expect(parseTheme(null)).toBe('system');
    expect(parseTheme('sepia')).toBe('system');
  });
});
