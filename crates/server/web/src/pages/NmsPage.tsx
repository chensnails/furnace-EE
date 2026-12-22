import { useEffect, useState } from 'react';
import { Alert, Button, Card, Skeleton, Space, Tag, Typography } from 'antd';
import { ApartmentOutlined, ArrowLeftOutlined } from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import { errorText } from '../lib/api';

const PLANNED = [
  ['网络设备纳管', '交换机、路由器、防火墙等网络设备台账与厂商型号识别。'],
  ['拓扑发现', '基于 LLDP/CDP/ARP 与邻居表自动发现链路并生成网络拓扑。'],
  ['端口与链路监控', '端口状态、流量、错包与链路可用性监测。'],
  ['配置备份', '设备配置定时采集、版本对比与变更留痕。'],
  ['网络告警', '链路中断、端口异常与设备失联的统一告警收敛。'],
];

/** 网络管理系统占位页：该子系统处于规划阶段，先展示规划范围与现有可复用的能力。 */
export default function NmsPage({ api }: any) {
  const [item, setItem] = useState<any>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  useEffect(() => {
    const controller = new AbortController();
    api('/api/admin/subsystems', { signal: controller.signal })
      .then((data) => {
        const found = (data?.items || []).find((entry: any) => entry.key === 'nms');
        setItem(found || null);
        setError('');
      })
      .catch((reason) => {
        if (reason?.name !== 'AbortError') setError(errorText(reason));
      })
      .finally(() => setLoading(false));
    return () => controller.abort();
  }, [api]);

  const header = (
    <PageHeader
      overline="NETWORK MANAGEMENT SYSTEM"
      title="网络管理系统"
      description="网络设备、拓扑、端口链路监控与配置备份的统一管理（规划中，待开发）。"
      extra={<Button icon={<ArrowLeftOutlined />} href="#/subsystems">返回子系统总览</Button>}
    />
  );

  if (loading) {
    return (
      <>
        {header}
        <Card className="inner-card"><Skeleton active paragraph={{ rows: 4 }} /></Card>
      </>
    );
  }

  return (
    <>
      {header}
      {error && <Alert style={{ marginBottom: 8 }} type="error" showIcon title="无法读取子系统状态" description={error} />}
      <Alert
        style={{ marginBottom: 8 }}
        type="info"
        showIcon
        icon={<ApartmentOutlined />}
        title={`网络管理系统${item?.status_label ? `：${item.status_label}` : '待开发'}`}
        description={item?.description || '网络设备纳管、拓扑发现、端口与链路监控、配置备份与网络告警（规划中）。'}
      />
      <Card className="inner-card" title="规划能力">
        <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
          {PLANNED.map(([title, description]) => (
            <div key={title}>
              <Space size={8} wrap>
                <Typography.Text strong>{title}</Typography.Text>
                <Tag>待开发</Tag>
              </Space>
              <Typography.Paragraph type="secondary" style={{ margin: '4px 0 0' }}>{description}</Typography.Paragraph>
            </div>
          ))}
          <Typography.Paragraph type="secondary" style={{ margin: 0 }}>
            现有可复用能力：桌面运维系统已采集终端网卡地址与连通性探测数据；IP 管理系统已提供网段、地址台账与 ARP/Ping/TCP 探测。
          </Typography.Paragraph>
        </Space>
      </Card>
      <Card className="inner-card" title="相关子系统">
        <Space wrap>
          <Button href="#/ipam">进入 IP 管理系统</Button>
          <Button href="#/devices">进入桌面运维系统</Button>
          <Button href="#/subsystems">查看子系统总览</Button>
        </Space>
      </Card>
    </>
  );
}
