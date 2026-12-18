import { Card, Descriptions, List } from 'antd';
import DataTable from './DataTable';
import Empty from './Empty';
import SectionTitle from './SectionTitle';
import { tablePagination } from '../lib/constants';
import { useMediaQuery } from '../hooks/useMediaQuery';

export function EmptyHint({ title, description }: any) {
  return <Empty title={title} description={description} />;
}

export function RecordsTable({ title, columns, records, empty, pageSize = 20, virtual = false }: any) {
  const isMobile = useMediaQuery('(max-width: 768px)');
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
      {isMobile ? <List dataSource={records} pagination={{ defaultPageSize: pageSize, showSizeChanger: true, pageSizeOptions: [10, 20, 50, 100], size: 'small', showLessItems: true }} renderItem={(row: any, index: number) => <List.Item><Card size="small" style={{ width: '100%' }}><Descriptions size="small" column={1} items={columns.map((column: any, columnIndex: number) => { const value = Array.isArray(column.dataIndex) ? column.dataIndex.reduce((current: any, key: string) => current?.[key], row) : row[column.dataIndex]; return { key: column.key || column.dataIndex || columnIndex, label: column.title, children: (column.render ? column.render(value, row, index) : value) ?? '—' }; })} /></Card></List.Item>} /> : <DataTable
        columns={columns}
        dataSource={records}
        rowKey={(row, index) => row.id ?? `${row.path || row.name || 'row'}-${index}`}
        virtual={virtual}
        pagination={tablePagination(pageSize)}
      />}
    </Card>
  );
}

export default RecordsTable;
