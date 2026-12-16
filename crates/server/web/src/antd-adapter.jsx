import React, { useState } from 'react';
import {
  Badge as AntBadge, Button as AntButton, Card as AntCard, Checkbox as AntCheckbox,
  Collapse as AntCollapse, ConfigProvider, Descriptions as AntDescriptions, Drawer,
  Empty as AntEmpty, Input as AntInput, Layout, Menu, Modal as AntModal, Radio, Select as AntSelect,
  Space, Spin, Switch as AntSwitch, Table as AntTable, Tabs as AntTabs, Tag as AntTag,
  Typography as AntTypography, message, theme as AntTheme,
} from 'antd';

export { ConfigProvider, Layout, Space, Spin, AntTheme };

// Preserve the former `visible` prop while delegating rendering and confirmation
// handling to Ant Design. This keeps destructive-action confirmations functional.
export function Modal({ visible, open, ...props }) {
  return <AntModal open={open ?? visible} {...props} />;
}
Modal.confirm = (options) => AntModal.confirm(options);

function Text({ type, ...props }) {
  return <AntTypography.Text type={type === 'tertiary' ? 'secondary' : type} {...props} />;
}
function Title({ heading, ...props }) { return <AntTypography.Title level={heading || 5} {...props} />; }
export const Typography = { Text, Title };

export const Toast = {
  success: ({ content }) => message.success(content),
  error: ({ content }) => message.error(content),
  warning: ({ content }) => message.warning(content),
};

export function Button({ theme, type, ...props }) {
  const danger = type === 'danger';
  const mapped = danger || type === 'tertiary' ? 'default' : type;
  return <AntButton type={mapped} danger={danger} variant={theme === 'borderless' ? 'text' : undefined} {...props} />;
}
export function ButtonGroup({ children, ...props }) { return <Space.Compact {...props}>{children}</Space.Compact>; }
export const Card = AntCard;
export function Checkbox({ onChange, ...props }) { return <AntCheckbox {...props} onChange={(event) => onChange?.(event.target.checked, event)} />; }
export function Switch({ onChange, ...props }) { return <AntSwitch {...props} onChange={(checked, event) => onChange?.(checked, event)} />; }
export function Input({ onChange, ...props }) { return <AntInput {...props} onChange={(event) => onChange?.(event.target.value, event)} />; }
Input.Password = AntInput.Password;
export function Select({ optionList, onChange, ...props }) { return <AntSelect options={optionList} {...props} onChange={(value, option) => onChange?.(value, option)} />; }
export function RadioGroup({ options, onChange, ...props }) { return <Radio.Group options={options} {...props} onChange={(event) => onChange?.(event.target.value, event)} />; }
export function Tabs({ tabList, type, ...props }) {
  return <AntTabs
    items={(tabList || []).map((item) => ({ key: item.itemKey, label: item.tab, children: item.children }))}
    {...props}
    type={type === 'button' ? 'card' : type}
    activeKey={props.activeKey}
    onChange={props.onChange}
  />;
}
export function Collapse({ children, defaultActiveKey, ...props }) { return <AntCollapse defaultActiveKey={defaultActiveKey} {...props}>{children}</AntCollapse>; }
Collapse.Panel = function Panel({ itemKey, header, children, ...props }) { return <AntCollapse.Panel key={itemKey} header={header} {...props}>{children}</AntCollapse.Panel>; };
export function Tag({ prefixIcon, children, ...props }) { return <AntTag icon={prefixIcon} {...props}>{children}</AntTag>; }
export function Empty({ title, description, ...props }) { return <AntEmpty description={<span><b>{title}</b>{description && <small className="empty-description">{description}</small>}</span>} {...props} />; }
export function Descriptions({ data, column, ...props }) { return <AntDescriptions column={column} items={(data || []).map((item) => ({ key: item.key, label: item.key, children: item.value, span: item.span }))} {...props} />; }
export function Table({ empty, pagination, ...props }) {
  // Keep pagination state in the adapter. Passing a fixed pageSize without an
  // onChange handler makes Ant reset the user's page-size choice on every
  // parent render, which was the reason the "每页数量" control appeared inert.
  const [page, setPage] = useState(pagination?.current || 1);
  const [pageSize, setPageSize] = useState(pagination?.pageSize || 10);
  const next = pagination === false ? false : {
    ...(pagination || {}),
    current: page,
    pageSize,
    pageSizeOptions: pagination?.pageSizeOpts,
    showSizeChanger: pagination?.showSizeChanger,
    // Ant 的响应式分页会在窄屏收敛页码；保留每页数量选择，移除易溢出的“跳至”输入框。
    showQuickJumper: false,
    responsive: true,
    showLessItems: true,
    showTotal: pagination?.showTotal ? (total, range) => `显示第 ${range[0]}-${range[1]} 条，共 ${total} 条` : undefined,
    onChange: (nextPage, nextPageSize) => {
      setPage(nextPage);
      if (nextPageSize !== pageSize) {
        setPageSize(nextPageSize);
        setPage(1);
      }
      pagination?.onChange?.(nextPage, nextPageSize);
    },
  };
  // Do not force every table to max-content. Hardware names and long version
  // strings then widened the entire detail drawer and created a page-level
  // horizontal scrollbar. Tables now fit their container and wrap values;
  // callers may still opt into a local scroll area with `scroll` explicitly.
  return <AntTable {...props} tableLayout={props.tableLayout ?? 'fixed'} scroll={props.scroll} pagination={next} locale={empty ? { emptyText: empty } : undefined} />;
}
export function SideSheet({ visible, onCancel, closable, ...props }) { return <Drawer open={visible} onClose={onCancel} closable={closable} {...props} />; }
export function Nav({ items, selectedKeys, onSelect, ...props }) {
  const menuItems = (items || []).map((item) => ({ key: item.itemKey, icon: item.icon, label: item.text ?? item.label }));
  return <Menu mode="inline" items={menuItems} selectedKeys={selectedKeys} onSelect={({ key }) => onSelect?.({ itemKey: key })} {...props} />;
}
export { AntBadge as Badge };
