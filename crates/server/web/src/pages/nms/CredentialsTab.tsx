import { useEffect, useState } from 'react';
import { Alert, Button, Card, Form, Input, Modal, Space, Tag, Typography } from 'antd';
import { PlusOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText } from '../../lib/api';
import { humanTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { deviceTypeMeta, formatUptime, probeSummary, type NmsCredential, type NmsProbeResult } from '../../lib/nms';

const { Text } = Typography;

interface CredentialsTabProps {
  api: any;
  credentials: NmsCredential[];
  onChanged: () => void;
}

/** SNMP 凭证管理：团体字只写不读，支持测试连通性与引用保护。 */
export default function CredentialsTab({ api, credentials, onChanged }: CredentialsTabProps) {
  const [form] = Form.useForm();
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<NmsCredential | null>(null);
  const [saving, setSaving] = useState(false);
  const [testTarget, setTestTarget] = useState<NmsCredential | null>(null);
  const [testHost, setTestHost] = useState('');
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<NmsProbeResult | null>(null);

  useEffect(() => {
    if (!modalOpen) return;
    setSaving(false);
    form.setFieldsValue({ name: editing?.name || '', secret: '' });
  }, [modalOpen, editing, form]);

  useEffect(() => {
    if (!testTarget) return;
    setTestHost('');
    setTestResult(null);
    setTesting(false);
  }, [testTarget]);

  function openCreate() {
    setEditing(null);
    setModalOpen(true);
  }

  function openEdit(row: NmsCredential) {
    setEditing(row);
    setModalOpen(true);
  }

  async function submit() {
    let values: any;
    try {
      values = await form.validateFields();
    } catch {
      return;
    }
    const payload: Record<string, any> = { name: String(values.name || '').trim(), kind: 'snmp_v2c' };
    if (values.secret) payload.secret = String(values.secret);
    setSaving(true);
    try {
      if (editing) await api(`/api/admin/nms/credentials/${editing.id}`, { method: 'PUT', json: payload });
      else await api('/api/admin/nms/credentials', { method: 'POST', json: payload });
      Toast.success({ content: editing ? `凭证“${payload.name}”已更新` : `凭证“${payload.name}”已创建` });
      setModalOpen(false);
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  function removeCredential(row: NmsCredential) {
    Modal.confirm({
      title: `删除凭证“${row.name}”`,
      content: '删除后引用该凭证的设备将无法轮询；已产生的告警与采样不受影响。',
      okText: '删除凭证',
      okButtonProps: { danger: true },
      cancelText: '取消',
      onOk: async () => {
        try {
          await api(`/api/admin/nms/credentials/${row.id}`, { method: 'DELETE' });
          Toast.success({ content: `已删除凭证“${row.name}”` });
          onChanged();
        } catch (reason) {
          Toast.error({ content: errorText(reason) });
          throw reason;
        }
      },
    });
  }

  async function runTest() {
    if (!testTarget) return;
    if (!testHost.trim()) {
      Toast.warning({ content: '请填写测试设备地址' });
      return;
    }
    setTesting(true);
    setTestResult(null);
    try {
      const result = await api(`/api/admin/nms/credentials/${testTarget.id}/test`, {
        method: 'POST',
        json: { host: testHost.trim() },
      });
      setTestResult(result);
      if (result?.ok) Toast.success({ content: '凭证可用，已收到 SNMP 应答' });
      else Toast.warning({ content: result?.error || '测试未成功' });
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setTesting(false);
    }
  }

  const columns = [
    {
      title: '名称',
      width: 200,
      render: (_: unknown, row: NmsCredential) => <b>{row.name}</b>,
    },
    {
      title: '类型',
      width: 110,
      render: (_: unknown, row: NmsCredential) => <Tag color="blue">{row.kind === 'snmp_v2c' ? 'SNMP v2c' : row.kind}</Tag>,
    },
    {
      title: '团体字',
      width: 130,
      render: (_: unknown, row: NmsCredential) => <Text code>{row.secret_masked || '••••••'}</Text>,
    },
    {
      title: '引用设备',
      width: 100,
      render: (_: unknown, row: NmsCredential) => row.device_count > 0 ? <Tag>{row.device_count} 台</Tag> : <Text type="secondary">0</Text>,
    },
    {
      title: '更新时间',
      width: 170,
      render: (_: unknown, row: NmsCredential) => humanTime(row.updated_at),
    },
    {
      title: '操作',
      width: 200,
      render: (_: unknown, row: NmsCredential) => (
        <Space size={4} wrap>
          <Button size="small" onClick={() => setTestTarget(row)}>测试</Button>
          <Button size="small" onClick={() => openEdit(row)}>编辑</Button>
          <Button size="small" danger disabled={row.device_count > 0} title={row.device_count > 0 ? `仍有 ${row.device_count} 台设备使用该凭证` : undefined} onClick={() => removeCredential(row)}>删除</Button>
        </Space>
      ),
    },
  ];

  const probeOk = Boolean(testResult?.ok);

  return (
    <Card className="inner-card">
      <Alert
        style={{ marginBottom: 8 }}
        type="info"
        showIcon
        title="SNMP v2c 凭证只写不读"
        description="团体字使用服务端主密钥（nms.key）以 AES-256-GCM 加密保存，接口仅返回掩码；轮询时会用凭证测试设备是否响应。当前版本仅支持 SNMP v2c；被设备引用的凭证不能直接删除。"
      />
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>新增凭证</Button>
        </Space>
      </div>
      <DataTable
        columns={columns}
        dataSource={credentials}
        rowKey="id"
        pagination={false}
        scroll={{ x: 910 }}
        empty="尚未创建 SNMP 凭证，点击“新增凭证”填写只读团体字"
      />
      <Modal
        open={modalOpen}
        title={editing ? `编辑凭证 · ${editing.name}` : '新增 SNMP 凭证'}
        width={520}
        onCancel={() => { if (!saving) setModalOpen(false); }}
        onOk={() => void submit()}
        okText={editing ? '保存' : '创建凭证'}
        cancelText="取消"
        confirmLoading={saving}
        destroyOnHidden
        maskClosable={!saving}
      >
        <Form form={form} layout="vertical" requiredMark="optional">
          <Form.Item label="凭证类型">
            <Tag color="blue">SNMP v2c</Tag>
            <Text type="secondary" style={{ marginLeft: 8 }}>当前版本仅支持 v2c 团体字</Text>
          </Form.Item>
          <Form.Item name="name" label="凭证名称" rules={[{ required: true, whitespace: true, message: '请填写凭证名称' }]}>
            <Input maxLength={80} placeholder="如：核心交换机只读" />
          </Form.Item>
          <Form.Item
            name="secret"
            label="团体字（Community）"
            rules={[
              { required: !editing, whitespace: true, message: '请填写 SNMP 团体字' },
              { max: 128, message: '不超过 128 个字符' },
            ]}
            extra={editing ? '留空表示不修改原有团体字' : '通常为只读团体字（如 public 或运维自定义字符串），最多 128 个字符'}
          >
            <Input.Password maxLength={128} autoComplete="new-password" placeholder={editing ? '留空表示不修改' : '输入只读团体字'} />
          </Form.Item>
        </Form>
      </Modal>
      <Modal
        open={Boolean(testTarget)}
        title={`测试凭证连通性${testTarget ? ` · ${testTarget.name}` : ''}`}
        width={540}
        onCancel={() => { if (!testing) setTestTarget(null); }}
        footer={
          <Space wrap>
            <Button onClick={() => setTestTarget(null)} disabled={testing}>关闭</Button>
            <Button type="primary" onClick={() => void runTest()} loading={testing}>开始测试</Button>
          </Space>
        }
        destroyOnHidden
        maskClosable={!testing}
      >
        <Space orientation="vertical" size="small" style={{ width: '100%' }}>
          <Text type="secondary">输入一台可访问的 SNMP 设备地址（IP 或 IP:端口），用该凭证读取系统信息（sysDescr/sysObjectID/sysUpTime/sysName）。</Text>
          <Input
            value={testHost}
            onChange={(event) => setTestHost(event.target.value)}
            onPressEnter={() => void runTest()}
            placeholder="如 10.100.20.1 或 10.100.20.1:161"
          />
          {testResult && (
            probeOk ? (
              <Alert
                type="success"
                showIcon
                title={`测试成功：${probeSummary(testResult)}`}
                description={
                  <div className="nms-probe-box">
                    <div>识别结果：{deviceTypeMeta(testResult.identification?.device_type).label} · {[testResult.identification?.vendor, testResult.identification?.model].filter(Boolean).join(' ') || '未识别厂商型号'}</div>
                    <div>系统名称：{testResult.system?.name || '—'} · 运行时长：{formatUptime(testResult.system?.uptime_seconds)}</div>
                    <div>系统描述：{testResult.system?.descr || '—'}</div>
                  </div>
                }
              />
            ) : (
              <Alert type="error" showIcon title="测试失败" description={testResult.error || '设备未响应 SNMP 请求，请检查地址、网络可达性与团体字'} />
            )
          )}
        </Space>
      </Modal>
    </Card>
  );
}
