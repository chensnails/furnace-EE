import { useEffect, useRef, useState } from 'react';
import { AutoComplete, Input, Tag } from 'antd';
import { SearchOutlined } from '@ant-design/icons';
import { isAbortError } from '../lib/api';

const STATUS_LABEL: Record<string, string> = {
  available: '可用',
  allocated: '已分配',
  reserved: '保留',
  quarantine: '隔离',
};

interface GlobalSearchProps {
  api: (path: string, options?: any) => Promise<any>;
  onOpenDevice: (clientId: string) => void;
  onOpenAsset: (epandianId: string) => void;
  onOpenAddress: (address: string) => void;
}

/** 顶栏全局搜索：分组返回设备、资产与 IP，回车/点击后跳转对应实体深链。 */
export default function GlobalSearch({ api, onOpenDevice, onOpenAsset, onOpenAddress }: GlobalSearchProps) {
  const [value, setValue] = useState('');
  const [options, setOptions] = useState<any[]>([]);
  const [open, setOpen] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const query = value.trim();
    if (!query) {
      setOptions([]);
      return undefined;
    }
    const timer = window.setTimeout(() => {
      abortRef.current?.abort();
      const controller = new AbortController();
      abortRef.current = controller;
      api(`/api/admin/search?q=${encodeURIComponent(query)}`, { signal: controller.signal })
        .then((result) => {
          if (controller.signal.aborted) return;
          const items: any[] = [];
          for (const device of result?.devices || []) {
            items.push({
              value: `device:${device.client_id}`,
              label: (
                <div className="global-search-option">
                  <Tag color={device.online ? 'green' : 'default'}>设备</Tag>
                  <span className="global-search-name">{device.name || device.hostname || device.client_id}</span>
                  <span className="global-search-meta">
                    {[device.hostname, device.ip_addresses?.[0], device.online ? '在线' : '离线'].filter(Boolean).join(' · ')}
                  </span>
                </div>
              ),
            });
          }
          for (const asset of result?.assets || []) {
            items.push({
              value: `asset:${asset.epandian_id}`,
              label: (
                <div className="global-search-option">
                  <Tag color="blue">资产</Tag>
                  <span className="global-search-name">{asset.asset_name || asset.asset_code || asset.epandian_id}</span>
                  <span className="global-search-meta">
                    {[asset.asset_code, asset.serial_no, asset.user_name].filter(Boolean).join(' · ')}
                  </span>
                </div>
              ),
            });
          }
          for (const address of result?.addresses || []) {
            items.push({
              value: `address:${address.address}`,
              label: (
                <div className="global-search-option">
                  <Tag color="purple">IP</Tag>
                  <span className="global-search-name">{address.address}</span>
                  <span className="global-search-meta">
                    {[
                      address.network,
                      STATUS_LABEL[address.status] || address.status,
                      address.link?.device_name,
                      address.link?.asset_code ? `资产 ${address.link.asset_code}` : '',
                    ].filter(Boolean).join(' · ')}
                  </span>
                </div>
              ),
            });
          }
          if (!items.length) {
            items.push({
              value: '__empty__',
              disabled: true,
              label: <span className="global-search-empty">未找到匹配的设备、资产或 IP</span>,
            });
          }
          setOptions(items);
          setOpen(true);
        })
        .catch((error) => {
          if (!controller.signal.aborted && !isAbortError(error)) setOptions([]);
        });
    }, 250);
    return () => window.clearTimeout(timer);
  }, [api, value]);

  useEffect(() => () => abortRef.current?.abort(), []);

  function choose(key: string) {
    if (!key || key === '__empty__') return;
    const separator = key.indexOf(':');
    const kind = key.slice(0, separator);
    const target = key.slice(separator + 1);
    setOpen(false);
    setValue('');
    setOptions([]);
    if (kind === 'device') onOpenDevice(target);
    else if (kind === 'asset') onOpenAsset(target);
    else if (kind === 'address') onOpenAddress(target);
  }

  return (
    <AutoComplete
      className="global-search"
      classNames={{ popup: { root: 'global-search-popup' } }}
      popupMatchSelectWidth={420}
      options={options}
      value={value}
      open={open && options.length > 0}
      onOpenChange={setOpen}
      onChange={(next: string) => { setValue(next); setOpen(true); }}
      onSelect={choose}
      filterOption={false}
    >
      <Input
        allowClear
        aria-label="全局搜索"
        placeholder="搜索设备、资产、IP 或序列号…"
        prefix={<SearchOutlined className="global-search-icon" />}
        onPressEnter={() => {
          if (options.length === 1 && !options[0].disabled) choose(options[0].value);
        }}
      />
    </AutoComplete>
  );
}
