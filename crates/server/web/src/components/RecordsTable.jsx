import React from 'react';
import { Card } from 'antd';
import DataTable from './DataTable';
import Empty from './Empty';
import SectionTitle from './SectionTitle';
import { tablePagination } from '../lib/constants';

export function EmptyHint({ title, description }) {
  return <Empty title={title} description={description} />;
}

export function RecordsTable({ title, columns, records, empty, pageSize = 10 }) {
  if (!records?.length) {
    return (
      <Card className="inner-card compact-empty-card">
        <div className="card-toolbar"><SectionTitle>{title}</SectionTitle></div>
        <EmptyHint title={empty} />
      </Card>
    );
  }
  return (
    <Card className="inner-card">
      <div className="card-toolbar"><SectionTitle>{title}</SectionTitle></div>
      <DataTable
        columns={columns}
        dataSource={records}
        rowKey={(row, index) => row.id ?? `${row.path || row.name || 'row'}-${index}`}
        pagination={tablePagination(pageSize)}
      />
    </Card>
  );
}

export default RecordsTable;
