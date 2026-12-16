import React from 'react';
import { Card, Typography } from 'antd';

const { Text } = Typography;

export function Stat({ label, value, icon, tone = 'blue' }) {
  return (
    <Card className={`stat-card ${tone}`}>
      <div className="stat-icon" aria-hidden="true">{icon}</div>
      <Text type="secondary" component="span" className="stat-label">{label}</Text>
      <div className="stat-value">{value}</div>
    </Card>
  );
}

export default Stat;
