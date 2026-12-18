import { Typography } from 'antd';

/** CPU / 内存压力：60% 起提示，超过 80% 警示。 */
export default function UsageValue({ value }: { value: unknown }) {
  const number = typeof value === 'number' && Number.isFinite(value) ? value : null;
  const type = number !== null && number > 80 ? 'danger' : number !== null && number >= 60 ? 'warning' : undefined;
  const status = number === null ? '暂无数据' : number > 80 ? '高负载，超过 80%' : number >= 60 ? '负载偏高，达到 60%' : '正常';
  return <Typography.Text type={type} title={status} aria-label={number === null ? status : `${number.toFixed(1)}%，${status}`}>{number === null ? '—' : `${number.toFixed(1)}%`}</Typography.Text>;
}

export function SignalValue({ value }: { value: unknown }) {
  const number = typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 100 ? value : null;
  const type = number !== null && number < 40 ? 'danger' : number !== null && number < 60 ? 'warning' : undefined;
  return <Typography.Text type={type}>{number === null ? '—' : `${number.toFixed(0)}%`}</Typography.Text>;
}
