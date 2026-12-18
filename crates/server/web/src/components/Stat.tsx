import { Card, Typography } from 'antd';

const { Text } = Typography;

export function Stat({ label, value, description, icon, tone = 'blue', onClick, selected, actionLabel }: any) {
  return (
    <Card className={`stat-card ${tone}${onClick ? ' stat-action' : ''}${selected ? ' stat-selected' : ''}`} hoverable={Boolean(onClick)} role={onClick ? 'button' : undefined} tabIndex={onClick ? 0 : undefined} aria-description={onClick ? actionLabel : undefined} aria-pressed={onClick && selected !== undefined ? selected : undefined} onClick={onClick} onKeyDown={onClick ? (event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); onClick(); } } : undefined}>
      <span className="stat-icon" aria-hidden="true" role="presentation">{icon}</span>
      <Text type="secondary" component="span" className="stat-label">{label}</Text>
      <div className="stat-value">{value}</div>
      {description && <Text type="secondary" className="stat-description">{description}</Text>}
    </Card>
  );
}

export default Stat;
