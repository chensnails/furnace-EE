import { useCallback, useEffect, useMemo, useState } from 'react';
import { Alert, Button, Collapse, Descriptions, Drawer, Input, Select, Skeleton, Space, Table, Tag, TreeSelect, Typography } from 'antd';
import { ReloadOutlined, SearchOutlined } from '@ant-design/icons';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import type { AssetFilterOptions, AssetRow } from './types';

const EMPTY_OPTIONS: AssetFilterOptions = {
  categories: [],
  brands: [],
  asset_statuses: [],
  device_statuses: [],
  departments: [],
  locations: [],
};

function toOptions(values?: string[]) {
  return (values || []).map((value) => ({ value, label: value }));
}

/** 位置目录：按 "/" 分段构建树，节点统一使用 prefix: 前缀匹配自身及子位置。 */
function buildLocationTree(locations: string[]) {
  const roots: any[] = [];
  const nodes = new Map<string, any>();
  for (const raw of locations) {
    const parts = String(raw || '').split('/').map((part) => part.trim()).filter(Boolean);
    let prefix = '';
    let siblings = roots;
    for (const part of parts) {
      prefix = prefix ? `${prefix}/${part}` : part;
      let node = nodes.get(prefix);
      if (!node) {
        node = { title: part, value: `prefix:${prefix}`, children: [] };
        nodes.set(prefix, node);
        siblings.push(node);
      }
      siblings = node.children;
    }
  }
  const prune = (list: any[]) => {
    for (const node of list) {
      if (!node.children.length) delete node.children;
      else prune(node.children);
    }
  };
  prune(roots);
  return roots;
}

function presenceLabel(value?: string) {
  if (value === 'present') return <Tag color="green">当前批次</Tag>;
  if (value === 'missing') return <Tag color="orange">已缺失</Tag>;
  return <Tag>未知</Tag>;
}

function text(value: unknown) {
  return value == null || value === '' ? '—' : String(value);
}

export default function QueryTab({ api, version = 0 }: { api: any; version?: number }) {
  const [options, setOptions] = useState<AssetFilterOptions>(EMPTY_OPTIONS);
  const [optionsError, setOptionsError] = useState('');
  const [keyword, setKeyword] = useState('');
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<string[]>([]);
  const [brand, setBrand] = useState<string[]>([]);
  const [assetStatus, setAssetStatus] = useState<string[]>([]);
  const [deviceStatus, setDeviceStatus] = useState<string[]>([]);
  const [department, setDepartment] = useState<string[]>([]);
  const [location, setLocation] = useState<string | undefined>(undefined);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [generation, setGeneration] = useState<number | null>(null);
  const [data, setData] = useState<{ total: number; items: AssetRow[]; generation: number | null } | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [reloadToken, setReloadToken] = useState(0);
  const [detailOpen, setDetailOpen] = useState(false);
  const [detail, setDetail] = useState<AssetRow | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);

  const resetPaging = () => {
    setPage(1);
    setGeneration(null);
  };

  // 关键词输入防抖 350ms，变化时回到第一页。
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setQuery(keyword.trim());
      setPage(1);
      setGeneration(null);
    }, 350);
    return () => window.clearTimeout(timer);
  }, [keyword]);

  useEffect(() => {
    const controller = new AbortController();
    api('/api/admin/it-assets/filters', { signal: controller.signal })
      .then((result) => {
        setOptions({ ...EMPTY_OPTIONS, ...(result || {}) });
        setOptionsError('');
      })
      .catch((reason) => {
        if (!isAbortError(reason)) setOptionsError(errorText(reason));
      });
    return () => controller.abort();
  }, [api, version]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    const search = new URLSearchParams();
    search.set('page', String(page));
    search.set('page_size', String(pageSize));
    if (query) search.set('q', query);
    if (category.length) search.set('category', category.join(','));
    if (brand.length) search.set('brand', brand.join(','));
    if (assetStatus.length) search.set('asset_status', assetStatus.join(','));
    if (deviceStatus.length) search.set('device_status', deviceStatus.join(','));
    if (department.length) search.set('department', department.join(','));
    if (location) search.set('location', location);
    if (page > 1 && generation != null) search.set('generation', String(generation));
    api(`/api/admin/it-assets/assets?${search.toString()}`, { signal: controller.signal })
      .then((result) => {
        setData(result || null);
        if (typeof result?.generation === 'number') setGeneration(result.generation);
        setError('');
      })
      .catch((reason) => {
        if (isAbortError(reason)) return;
        if (reason?.status === 409) {
          Toast.info({ content: '资产数据已更新，已回到第一页重新读取' });
          setGeneration(null);
          setPage(1);
          setReloadToken((value) => value + 1);
          return;
        }
        setError(errorText(reason));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [api, query, category, brand, assetStatus, deviceStatus, department, location, page, pageSize, generation, reloadToken, version]);

  const locationTree = useMemo(() => buildLocationTree(options.locations || []), [options.locations]);

  const openDetail = useCallback(async (id: string) => {
    setDetailOpen(true);
    setDetail(null);
    setDetailLoading(true);
    try {
      setDetail(await api(`/api/admin/it-assets/assets/${encodeURIComponent(id)}`));
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
      setDetailOpen(false);
    } finally {
      setDetailLoading(false);
    }
  }, [api]);

  function resetFilters() {
    setKeyword('');
    setQuery('');
    setCategory([]);
    setBrand([]);
    setAssetStatus([]);
    setDeviceStatus([]);
    setDepartment([]);
    setLocation(undefined);
    resetPaging();
  }

  const columns: any[] = [
    {
      title: '资产名称', dataIndex: 'asset_name', width: 170,
      render: (value: string, row: AssetRow) => (
        <Button type="link" className="asset-link" onClick={() => void openDetail(row.epandian_id)}>{value || row.epandian_id}</Button>
      ),
    },
    { title: '资产编码', dataIndex: 'asset_code', width: 120, render: (value: string) => text(value) },
    { title: '分类', dataIndex: 'category', width: 110, render: (value: string) => text(value) },
    { title: '品牌 / 型号', width: 150, render: (_: unknown, row: AssetRow) => [row.brand, row.model].filter(Boolean).join(' / ') || '—' },
    { title: '序列号', dataIndex: 'serial_no', width: 150, render: (value: string) => text(value) },
    { title: '使用人', dataIndex: 'user_name', width: 90, render: (value: string) => text(value) },
    { title: '使用部门', dataIndex: 'user_department', width: 130, render: (value: string) => text(value) },
    { title: '资产状态', dataIndex: 'asset_status', width: 100, render: (value: string) => value ? <Tag color="blue">{value}</Tag> : '—' },
    { title: '设备状态', dataIndex: 'device_status', width: 100, render: (value: string) => value ? <Tag color={value === '正常' ? 'green' : 'default'}>{value}</Tag> : '—' },
    { title: '所在位置', dataIndex: 'location', width: 140, render: (value: string) => text(value) },
    { title: '购置日期', dataIndex: 'purchase_date', width: 110, render: (value: string) => text(value) },
  ];

  return (
    <>
      {optionsError && (
        <Alert style={{ marginBottom: 8 }} type="warning" showIcon title="资产筛选项读取失败" description={optionsError} />
      )}
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取资产台账"
          description={error}
          action={<Button size="small" onClick={() => setReloadToken((value) => value + 1)}>重试</Button>}
        />
      )}
      <div className="asset-toolbar">
        <Input
          aria-label="搜索资产"
          allowClear
          prefix={<SearchOutlined />}
          placeholder="搜索资产名称、编码、使用人或序列号"
          value={keyword}
          onChange={(event) => setKeyword(event.target.value)}
        />
        <Select aria-label="资产分类" mode="multiple" allowClear maxTagCount="responsive" placeholder="资产分类" value={category} onChange={(value) => { setCategory(value); resetPaging(); }} options={toOptions(options.categories)} />
        <Select aria-label="品牌" mode="multiple" allowClear maxTagCount="responsive" placeholder="品牌" value={brand} onChange={(value) => { setBrand(value); resetPaging(); }} options={toOptions(options.brands)} />
        <Select aria-label="资产状态" mode="multiple" allowClear maxTagCount="responsive" placeholder="资产状态" value={assetStatus} onChange={(value) => { setAssetStatus(value); resetPaging(); }} options={toOptions(options.asset_statuses)} />
        <Select aria-label="设备状态" mode="multiple" allowClear maxTagCount="responsive" placeholder="设备状态" value={deviceStatus} onChange={(value) => { setDeviceStatus(value); resetPaging(); }} options={toOptions(options.device_statuses)} />
        <Select aria-label="使用部门" mode="multiple" allowClear maxTagCount="responsive" placeholder="使用部门" value={department} onChange={(value) => { setDepartment(value); resetPaging(); }} options={toOptions(options.departments)} />
        <TreeSelect
          aria-label="所在位置"
          allowClear
          showSearch
          treeNodeFilterProp="title"
          placeholder="所在位置"
          value={location}
          onChange={(value) => { setLocation(value); resetPaging(); }}
          treeData={locationTree}
        />
        <Button onClick={resetFilters}>重置</Button>
        <Button icon={<ReloadOutlined />} loading={loading} onClick={() => setReloadToken((value) => value + 1)}>刷新</Button>
      </div>
      <Space wrap style={{ marginBottom: 8 }}>
        <Typography.Text type="secondary">共 {data?.total ?? 0} 项资产</Typography.Text>
        {generation != null && <Tag color="blue">批次 {generation}</Tag>}
      </Space>
      <Table
        rowKey="epandian_id"
        size="small"
        tableLayout="fixed"
        columns={columns}
        dataSource={data?.items || []}
        loading={loading}
        scroll={{ x: 1320 }}
        locale={{ emptyText: '没有符合条件的资产' }}
        pagination={{
          current: page,
          pageSize,
          total: data?.total || 0,
          showSizeChanger: true,
          pageSizeOptions: ['10', '20', '50', '100'],
          showTotal: (total: number) => `共 ${total} 项`,
          onChange: (nextPage: number, nextSize: number) => {
            if (nextSize !== pageSize) {
              setPageSize(nextSize);
              setPage(1);
              setGeneration(null);
            } else {
              setPage(nextPage);
            }
          },
        }}
      />
      <Drawer
        title={detail ? `资产详情 · ${detail.asset_name || detail.asset_code || ''}` : '资产详情'}
        open={detailOpen}
        onClose={() => setDetailOpen(false)}
        width="min(760px, calc(100vw - 24px))"
        destroyOnHidden
      >
        {detailLoading || !detail ? (
          <Skeleton active paragraph={{ rows: 8 }} />
        ) : (
          <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
            <Typography.Text strong>基本信息</Typography.Text>
            <Descriptions
              size="small"
              bordered
              column={1}
              items={[
                { key: 'name', label: '资产名称', children: text(detail.asset_name) },
                { key: 'code', label: '资产编码', children: text(detail.asset_code) },
                { key: 'category', label: '资产分类', children: text(detail.category) },
                { key: 'brand', label: '品牌', children: text(detail.brand) },
                { key: 'model', label: '型号', children: text(detail.model) },
                { key: 'serial', label: '序列号', children: text(detail.serial_no) },
                { key: 'presence', label: '同步状态', children: presenceLabel(detail.sync_presence) },
                { key: 'tags', label: '标签 / 备注', children: text(detail.tags) },
              ]}
            />
            <Typography.Text strong>使用与位置</Typography.Text>
            <Descriptions
              size="small"
              bordered
              column={1}
              items={[
                { key: 'user', label: '使用人', children: text(detail.user_name) },
                { key: 'email', label: '邮箱', children: text(detail.user_email) },
                { key: 'usercode', label: '工号', children: text(detail.user_code) },
                { key: 'openid', label: '人员 OpenID', children: text(detail.user_open_id) },
                { key: 'dept', label: '使用部门', children: text(detail.user_department) },
                { key: 'location', label: '所在位置', children: text(detail.location) },
                { key: 'assetStatus', label: '资产状态', children: text(detail.asset_status) },
                { key: 'deviceStatus', label: '设备状态', children: text(detail.device_status) },
              ]}
            />
            <Typography.Text strong>采购与来源</Typography.Text>
            <Descriptions
              size="small"
              bordered
              column={1}
              items={[
                { key: 'purchase', label: '购置日期', children: text(detail.purchase_date) },
                { key: 'receive', label: '领用日期', children: text(detail.receive_date) },
                { key: 'synced', label: '同步时间', children: humanTime(detail.synced_at) },
                { key: 'id', label: '易盘点编号', children: text(detail.epandian_id) },
              ]}
            />
            {detail.raw != null && (
              <Collapse
                items={[{
                  key: 'raw',
                  label: '原始数据（易盘点返回）',
                  children: <pre className="asset-raw">{JSON.stringify(detail.raw, null, 2)}</pre>,
                }]}
              />
            )}
          </Space>
        )}
      </Drawer>
    </>
  );
}
