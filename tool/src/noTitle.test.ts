import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { nativeTooltips } from '@3pino/ui-kit-web/testing/titleScan';

const SRC = dirname(fileURLToPath(import.meta.url));

// Tooltips are @3pino/ui-kit-web's ({@attach tooltip(…)}), not the OS ones (title).
describe('No title attributes', () => {
  it('has none in src', () => {
    expect(nativeTooltips(SRC)).toEqual([]);
  });
});
