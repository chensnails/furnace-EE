import { describe, expect, it } from 'vitest';
import { readableTextColor, relativeLuminance } from './colors';

describe('颜色对比度工具', () => {
  it('解析 #rgb 与 #rrggbb', () => {
    expect(relativeLuminance('#fff')).toBeCloseTo(1, 5);
    expect(relativeLuminance('#000000')).toBeCloseTo(0, 5);
    expect(relativeLuminance('not-a-color')).toBeNull();
  });

  it('浅色背景使用深色文字，深色背景使用浅色文字', () => {
    expect(readableTextColor('#ffd666')).toBe('#10151b');
    expect(readableTextColor('#ffffff')).toBe('#10151b');
    expect(readableTextColor('#1d2430')).toBe('#ffffff');
    expect(readableTextColor('#1f4f9a')).toBe('#ffffff');
    expect(readableTextColor('#5d9eea')).toBe('#10151b');
  });

  it('非法颜色回退为默认深色文字', () => {
    expect(readableTextColor('')).toBe('#10151b');
  });
});
