import { useState } from 'react';
import { Button, Card, Descriptions, Input, Modal, Select, Tag, Tooltip, Typography } from 'antd';
import DataTable from '../../components/DataTable';
import SectionTitle from '../../components/SectionTitle';
import { Toast } from '../../lib/toast';
import { RecordsTable } from '../../components/RecordsTable';
import { ErrorState } from '../../components/StateViews';
import { tablePagination } from '../../lib/constants';
import { humanTime } from '../../lib/format';
import { errorText } from '../../lib/api';
import { useResource } from '../../hooks/useResource';

const { Text } = Typography;
const BASELINE_STATUS = { compliant: ['green', '符合'], noncompliant: ['red', '不符合'], unknown: ['default', '待采集'] };

function BaselineResults({ items }: any) {
  const [selectedId, setSelectedId] = useState('');
  const selected = items.find((item) => String(item.id) === String(selectedId)) || items[0];
  if (!items.length) {
    return (
      <Card className="inner-card compact-empty-card">
        <div className="card-toolbar"><SectionTitle>基线核验结果</SectionTitle></div>
        <Text type="secondary">尚未建立软件基线。创建规则后，系统会依据各设备最新的软件清单自动核验。</Text>
      </Card>
    );
  }
  return (
    <Card className="inner-card">
      <div className="card-toolbar">
        <div>
          <SectionTitle>基线核验结果</SectionTitle>
          <Text type="secondary">依据每台 agnet 最新的软件清单核验；可在设备中心查看对应设备详情。</Text>
        </div>
        <Select value={String(selected?.id)} onChange={setSelectedId} aria-label="选择基线规则" options={items.map((item) => ({ value: String(item.id), label: item.name }))} />
      </div>
      {selected && (
        <>
          <Descriptions
            className="structured-descriptions"
            layout="vertical"
            bordered
            column={{ xs: 1, sm: 2, md: 4 }}
           
            items={[
              { key: 'rule', label: '规则', children: `${selected.mode === 'required' ? '应安装' : '不应安装'} · ${selected.program_name}${selected.required_version ? ` · ${selected.required_version}` : ''}` },
              { key: 'compliant', label: '符合', children: <Tag color="green">{selected.summary.compliant} 台</Tag> },
              { key: 'noncompliant', label: '不符合', children: <Tag color="red">{selected.summary.noncompliant} 台</Tag> },
              { key: 'unknown', label: '待采集', children: <Tag color="default">{selected.summary.unknown} 台</Tag> },
            ]}
          />
          <DataTable
            className="baseline-result-table"
            dataSource={selected.devices}
            rowKey="client_id"
            pagination={tablePagination()}
            columns={[
              { title: '设备', dataIndex: 'name' },
              { title: '结果', dataIndex: 'status', render: (value) => <Tag color={BASELINE_STATUS[value]?.[0] || 'default'}>{BASELINE_STATUS[value]?.[1] || '未知'}</Tag> },
              { title: '说明', dataIndex: 'reason' },
              { title: '已发现版本', dataIndex: 'versions', render: (value) => value?.length ? value.join('、') : '—' },
              { title: '软件清单时间', dataIndex: 'snapshot_at', render: humanTime },
            ]}
          />
        </>
      )}
    </Card>
  );
}

export default function SoftwareTab({ api }: any) {
  const resource = useResource(async (signal) => {
    const [software, baselines, baselineResults] = await Promise.all([
      api('/api/software', { signal }),
      api('/api/admin/software-baselines', { signal }),
      api('/api/admin/software-baselines/results', { signal }),
    ]);
    return { software: software.items || [], baselines: baselines.items || [], baselineResults: baselineResults.items || [] };
  }, [api]);
  const software = resource.data?.software || [];
  const baselines = resource.data?.baselines || [];
  const baselineResults = resource.data?.baselineResults || [];
  const [values, setValues] = useState({ baseline: '', program: '', version: '', mode: 'required' });
  const [saving, setSaving] = useState(false);
  const setValue = (key, value) => setValues((previous) => ({ ...previous, [key]: value }));

  async function addRule() {
    setSaving(true);
    try {
      await api('/api/admin/software-baselines', { method: 'POST', json: { name: values.baseline, program_name: values.program, required_version: values.version, mode: values.mode } });
      Toast.success({ content: '软件基线已创建' });
      setValues((previous) => ({ ...previous, baseline: '', program: '', version: '' }));
      resource.reload();
    } catch (error) { Toast.error({ content: errorText(error) }); }
    finally { setSaving(false); }
  }

  function deleteRule(rule) {
    Modal.confirm({
      title: '删除软件规则',
      content: `确定删除“${rule.name}”吗？`,
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          await api(`/api/admin/software-baselines/${rule.id}`, { method: 'DELETE' });
          Toast.success({ content: '规则已删除' });
          resource.reload();
        } catch (error) { Toast.error({ content: errorText(error) }); throw error; }
      },
    });
  }

  const softwareRows = software.slice().sort((left, right) => right.devices - left.devices);

  return (
    <>
      {resource.error && <ErrorState message={resource.error} onRetry={resource.reload} />}
      <div className="ops-software-layout">
        <RecordsTable
          title="软件安装情况（按软件归并）"
          columns={[
            { title: '软件', dataIndex: 'name' },
            { title: '版本', dataIndex: 'version', render: (value, row) => {
              const versions = Array.isArray(row.versions) && row.versions.length ? row.versions.filter(Boolean) : value ? [value] : [];
              return versions.length ? <Tooltip title={versions.join('、')}><span>{versions.slice(0, 2).map((version) => <Tag key={version}>{version}</Tag>)}{versions.length > 2 && <Tag>+{versions.length - 2}</Tag>}</span></Tooltip> : '—';
            } },
            { title: '厂商', dataIndex: 'publisher', render: (value) => value ? <Text type="secondary">{value}</Text> : '—' },
            { title: '设备数', dataIndex: 'devices' },
          ]}
          records={softwareRows}
          empty="暂无软件数据"
          pageSize={20}
          virtual={softwareRows.length > 200}
        />
        <Card className="inner-card">
          <SectionTitle>软件基线</SectionTitle>
          <Text type="secondary">基线按软件完整名称（忽略大小写和多余空格）核验最新软件清单；仅检查，不会自动安装、卸载或阻止程序运行。未采集软件清单的旧版 agnet 会显示为“待采集”。</Text>
          <div className="field-stack"><label htmlFor="baseline-name">规则名称</label><Input id="baseline-name" value={values.baseline} onChange={(event) => setValue('baseline', event.target.value)} placeholder="例如：办公终端标准" /></div>
          <div className="field-stack"><label htmlFor="baseline-program">软件名称</label><Input id="baseline-program" value={values.program} onChange={(event) => setValue('program', event.target.value)} placeholder="输入完整软件名称" /></div>
          <div className="field-stack"><label htmlFor="baseline-version">指定版本 <span>可选</span></label><Input id="baseline-version" value={values.version} onChange={(event) => setValue('version', event.target.value)} placeholder="例如：5.2.1" /></div>
          <div className="field-stack">
            <label htmlFor="baseline-mode">规则</label>
            <Select id="baseline-mode" className="full-select" value={values.mode} onChange={(value) => setValue('mode', value)} options={[{ value: 'required', label: '应安装' }, { value: 'blocked', label: '不应安装' }]} />
          </div>
          <Button type="primary" loading={saving} disabled={!values.baseline.trim() || !values.program.trim()} onClick={() => void addRule()}>添加规则</Button>
          {baselines.map((baseline) => (
            <div className="entity-row" key={baseline.id}>
              <b>{baseline.name}</b>
              <Text type="secondary">{baseline.mode === 'required' ? '应安装' : '不应安装'} · {baseline.program_name}{baseline.required_version ? ` · 版本 ${baseline.required_version}` : ''}</Text>
              <Button size="small" danger onClick={() => deleteRule(baseline)}>删除</Button>
            </div>
          ))}
        </Card>
      </div>
      <BaselineResults items={baselineResults} />
    </>
  );
}
