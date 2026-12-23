import { Empty, Typography } from 'antd';
import type { ChartPoint } from './types';

/**
 * 横向排行条：用于资产系统的分布看板。
 * 不引入额外图表库，按最大值归一化宽度，窄屏下仍可完整展示名称与数值。
 */
export default function RankBars({ data, emptyText = '暂无数据' }: { data?: ChartPoint[]; emptyText?: string }) {
  const items = (Array.isArray(data) ? data : []).filter((item) => item && item.name != null);
  if (!items.length) return <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={emptyText} />;
  const max = Math.max(...items.map((item) => Number(item.value) || 0), 1);
  return (
    <ul className="rank-list" aria-label="分布排行">
      {items.map((item) => {
        const value = Number(item.value) || 0;
        const width = Math.max(2, Math.round((value / max) * 100));
        return (
          <li className="rank-row" key={item.name} title={`${item.name}：${value}`}>
            <span className="rank-name">{item.name}</span>
            <span className="rank-track" aria-hidden="true"><span className="rank-fill" style={{ width: `${width}%` }} /></span>
            <Typography.Text className="rank-value">{value.toLocaleString('zh-CN')}</Typography.Text>
          </li>
        );
      })}
    </ul>
  );
}
