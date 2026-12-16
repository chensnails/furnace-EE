// 颜色工具：为用户/服务端提供的任意背景色计算可读的前景色，避免固定深色文字在深色底上不可读。

function parseHex(color: string): [number, number, number] | null {
  const value = String(color || '').trim().replace(/^#/, '');
  if (/^[0-9a-fA-F]{3}$/.test(value)) {
    return [parseInt(value[0] + value[0], 16), parseInt(value[1] + value[1], 16), parseInt(value[2] + value[2], 16)];
  }
  if (/^[0-9a-fA-F]{6}$/.test(value)) {
    return [parseInt(value.slice(0, 2), 16), parseInt(value.slice(2, 4), 16), parseInt(value.slice(4, 6), 16)];
  }
  return null;
}

export function relativeLuminance(color: string): number | null {
  const rgb = parseHex(color);
  if (!rgb) return null;
  const [r, g, b] = rgb.map((channel) => {
    const value = channel / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** 根据背景亮度返回深色或浅色文字，保证 WCAG AA 对比度。 */
export function readableTextColor(background: string, dark = '#10151b', light = '#ffffff'): string {
  const luminance = relativeLuminance(background);
  if (luminance == null) return dark;
  const contrastWithDark = (luminance + 0.05) / (relativeLuminance(dark)! + 0.05);
  const contrastWithLight = (relativeLuminance(light)! + 0.05) / (luminance + 0.05);
  return contrastWithDark >= contrastWithLight ? dark : light;
}
