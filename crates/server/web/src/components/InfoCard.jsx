import React from 'react';
import { Card, Descriptions, Typography } from 'antd';
import SectionTitle from './SectionTitle';

const { Text } = Typography;

export function InfoCard({ title, description, items, column = 2, className = '', layout = 'vertical', bordered = false }) {
  const data = items.filter(Boolean).map(([key, value, span]) => ({ key, label: key, children: value ?? '—', ...(span ? { span } : {}) }));
  const responsiveColumn = typeof column === 'number' ? { xs: 1, sm: 2, md: column } : column;
  return (
    <Card className={`inner-card info-card ${className}`}>
      <div className="card-toolbar">
        <div>
          <SectionTitle>{title}</SectionTitle>
          {description && <Text type="secondary" className="card-description">{description}</Text>}
        </div>
      </div>
      <Descriptions className="info-descriptions" size="small" layout={layout} bordered={bordered} column={responsiveColumn} items={data} />
    </Card>
  );
}

export function SectionHeading({ title, description, extra }) {
  return (
    <div className="section-heading">
      <div>
        <SectionTitle>{title}</SectionTitle>
        {description && <Text type="secondary" className="card-description">{description}</Text>}
      </div>
      {extra}
    </div>
  );
}
