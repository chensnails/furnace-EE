import { useEffect, useState } from 'react';
import { Alert, Button, Form, Input, Modal, Select, Space, Tag, Typography } from 'antd';
import { errorText } from '../../lib/api';
import { Toast } from '../../lib/toast';
import { DEVICE_TYPE_OPTIONS, type NmsCredential } from '../../lib/nms';

const { Text } = Typography;

interface ImportModalProps {
  open: boolean;
  api: any;
  credentials: NmsCredential[];
  onClose: () => void;
  onImported: () => void;
}

interface ImportResult {
  created: number;
  skipped: { line: string; reason: string }[];
}

/** 批量导入网络设备：每行一个设备，格式 名称,管理IP[,类型[,位置]]；单次最多 200 行。 */
export default function ImportModal({ open, api, credentials, onClose, onImported }: ImportModalProps) {
  const [lines, setLines] = useState('');
  const [credentialId, setCredentialId] = useState<number | undefined>(undefined);
  const [defaultType, setDefaultType] = useState('switch');
  const [saving, setSaving] = useState(false);
  const [result, setResult] = useState<ImportResult | null>(null);

  useEffect(() => {
    if (!open) return;
    setLines('');
    setCredentialId(undefined);
    setDefaultType('switch');
    setResult(null);
    setSaving(false);
  }, [open]);

  async function submit() {
    if (!lines.trim()) {
      Toast.warning({ content: '请粘贴至少一行设备信息' });
      return;
    }
    setSaving(true);
    try {
      const response = await api('/api/admin/nms/devices/import', {
        method: 'POST',
        json: {
          lines,
          credential_id: credentialId || undefined,
          default_type: defaultType,
        },
      });
      const next: ImportResult = { created: Number(response?.created || 0), skipped: Array.isArray(response?.skipped) ? response.skipped : [] };
      setResult(next);
      Toast.success({ content: `批量导入完成：成功 ${next.created} 台${next.skipped.length ? `，跳过 ${next.skipped.length} 行` : ''}` });
      if (next.created > 0) onImported();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  const lineCount = lines.split('\n').map((line) => line.trim()).filter((line) => line && !line.startsWith('#')).length;

  return (
    <Modal
      open={open}
      title="批量导入网络设备"
      width={680}
      onCancel={onClose}
      destroyOnHidden
      maskClosable={!saving}
      footer={
        <Space wrap>
          <Button onClick={onClose} disabled={saving}>关闭</Button>
          <Button type="primary" onClick={() => void submit()} loading={saving}>开始导入</Button>
        </Space>
      }
    >
      <Alert
        style={{ marginBottom: 10 }}
        type="info"
        showIcon
        title="每行一台设备，使用英文或中文逗号分隔"
        description="格式：名称,管理IP[,设备类型[,位置]]；若第一列本身就是管理 IP，可省略名称按“管理IP[,类型[,位置]]”填写。以 # 开头的行会被忽略，单次最多 200 行。"
      />
      <Form layout="vertical">
        <div className="nms-form-grid">
          <Form.Item label="绑定 SNMP 凭证" extra="导入后统一绑定，可稍后在设备列表逐台调整">
            <Select
              allowClear
              value={credentialId}
              onChange={(value) => setCredentialId(value)}
              options={credentials.map((item) => ({ value: item.id, label: `${item.name}（SNMP v2c）` }))}
              placeholder="暂不绑定凭证"
            />
          </Form.Item>
          <Form.Item label="默认设备类型" extra="行内未指定类型时使用">
            <Select value={defaultType} onChange={setDefaultType} options={DEVICE_TYPE_OPTIONS} />
          </Form.Item>
        </div>
        <Form.Item label={`设备清单（有效 ${lineCount} 行）`}>
          <Input.TextArea
            rows={9}
            value={lines}
            onChange={(event) => setLines(event.target.value)}
            placeholder={'核心交换机-01,10.100.20.1,switch,一号机房\n接入交换机-02,10.100.20.2,switch,二号机房\n10.100.20.3,router'}
          />
        </Form.Item>
      </Form>
      {result && (
        <Alert
          type={result.skipped.length ? 'warning' : 'success'}
          showIcon
          title={`成功导入 ${result.created} 台${result.skipped.length ? `，跳过 ${result.skipped.length} 行` : ''}`}
          description={result.skipped.length > 0 && (
            <div className="nms-skipped-list">
              {result.skipped.map((item, index) => (
                <div key={`${item.line}-${index}`} className="nms-skipped-row">
                  <Tag color="orange">跳过</Tag>
                  <Text code>{item.line}</Text>
                  <Text type="secondary">{item.reason}</Text>
                </div>
              ))}
            </div>
          )}
        />
      )}
    </Modal>
  );
}
