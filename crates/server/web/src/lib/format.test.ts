import { describe, expect, it } from 'vitest';
import { displayJson, formatBytes, formatPercent, readableFieldPath, thinPoints } from './format';

describe('展示格式化', () => {
  it('formatBytes 按 1024 进制与非法输入处理', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1024)).toBe('1.0 KB');
    expect(formatBytes(1536)).toBe('1.5 KB');
    expect(formatBytes(1024 * 1024 * 1024)).toBe('1.0 GB');
    expect(formatBytes(-1)).toBe('—');
    expect(formatBytes(null)).toBe('—');
  });

  it('formatPercent 保留一位小数', () => {
    expect(formatPercent(12.34)).toBe('12.3%');
    expect(formatPercent(undefined)).toBe('—');
  });

  it('readableFieldPath 翻译已知字段与下标', () => {
    expect(readableFieldPath('hardware.cpu.name')).toBe('硬件 / 处理器 / 名称');
    expect(readableFieldPath('disks[0].model')).toBe('磁盘 / 第 1 项 / 型号');
  });

  it('displayJson 展开对象与数组', () => {
    expect(displayJson({ name: 'x', ip_addresses: ['1.1.1.1', '2.2.2.2'] })).toBe('名称：x；IP 地址：1.1.1.1、2.2.2.2');
    expect(displayJson('')).toBe('—');
  });

  it('thinPoints 降采样并保留首尾点', () => {
    const points = Array.from({ length: 1000 }, (_, index) => ({ time: `t${index}`, value: index }));
    const reduced = thinPoints(points, 280);
    expect(reduced.length).toBeLessThanOrEqual(281);
    expect(reduced[0]).toEqual(points[0]);
    expect(reduced.at(-1)).toEqual(points.at(-1));
    expect(thinPoints(points.slice(0, 10), 280)).toHaveLength(10);
  });
});
