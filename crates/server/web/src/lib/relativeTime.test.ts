import { describe, expect, it } from 'vitest';
import { humanTime, relativeTime } from './format';

describe('relativeTime', () => {
  const now = Date.parse('2026-12-17T08:00:00Z');
  it('按时间距离显示近期上报', () => {
    expect(relativeTime(now - 20_000, now)).toBe('刚刚');
    expect(relativeTime(now - 120_000, now)).toBe('2 分钟前');
    expect(relativeTime(now - 7_200_000, now)).toBe('2 小时前');
    expect(relativeTime(now - 2 * 86_400_000, now)).toBe('2 天前');
  });
  it('保留异常、未来和较旧时间，缺失值不伪造', () => {
    expect(relativeTime(null, now)).toBe('—');
    expect(relativeTime('invalid', now)).toBe('invalid');
    expect(relativeTime(now + 120_000, now)).toBe(humanTime(now + 120_000));
    expect(relativeTime(now - 8 * 86_400_000, now)).toBe(humanTime(now - 8 * 86_400_000));
  });
});
