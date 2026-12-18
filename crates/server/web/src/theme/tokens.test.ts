import { describe, expect, it } from 'vitest';
import { PALETTES, resolveTheme, THEME_OPTIONS } from './tokens';

describe('主题令牌', () => {
  it('仅提供暗黑与浅色两套主题', () => {
    expect(THEME_OPTIONS.map((option) => option.value)).toEqual(['dark', 'light']);
    expect(Object.keys(PALETTES).sort()).toEqual(['dark', 'light']);
  });

  it('旧偏好与未知值统一回退到暗黑', () => {
    expect(resolveTheme('light')).toBe('light');
    expect(resolveTheme('dark')).toBe('dark');
    expect(resolveTheme('glass')).toBe('dark');
    expect(resolveTheme('warm')).toBe('dark');
    expect(resolveTheme('system')).toBe('dark');
    expect(resolveTheme(null)).toBe('dark');
  });
});
