import { describe, expect, it } from 'vitest';
import { parseTheme } from './theme.svelte';

describe('parseTheme', () => {
  it('keeps a known choice and falls back to auto', () => {
    expect(parseTheme('light')).toBe('light');
    expect(parseTheme('dark')).toBe('dark');
    expect(parseTheme(null)).toBe('auto');
    expect(parseTheme('auto')).toBe('auto');
    expect(parseTheme('Dark')).toBe('auto');
    expect(parseTheme('')).toBe('auto');
  });
});
