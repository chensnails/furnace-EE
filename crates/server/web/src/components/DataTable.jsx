import React, { useEffect, useState } from 'react';
import { Table } from 'antd';

/**
 * 统一表格：在 antd Table 之上补充分页状态管理。
 * - resetKey 变化（筛选条件变化）时回到第 1 页，避免停留在空白页；
 * - 用户切换每页数量后重置到第 1 页；
 * - 默认 tableLayout="fixed"，让长文本在单元格内换行而不是撑宽容器。
 */
export default function DataTable({ pagination, empty, tableLayout, locale, ...props }) {
  const [page, setPage] = useState(pagination?.current || 1);
  const [pageSize, setPageSize] = useState(pagination?.pageSize || 10);
  const resetKey = pagination === false ? undefined : pagination?.resetKey;

  useEffect(() => {
    if (resetKey !== undefined) setPage(1);
  }, [resetKey]);

  const mergedPagination = pagination === false ? false : {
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
      if (nextPageSize !== pageSize) {
        setPageSize(nextPageSize);
        setPage(1);
      } else {
        setPage(nextPage);
      }
      pagination?.onChange?.(nextPage, nextPageSize);
    },
  };

  return (
    <Table
      {...props}
      tableLayout={tableLayout ?? 'fixed'}
      pagination={mergedPagination}
      locale={empty ? { emptyText: empty, ...(locale || {}) } : locale}
    />
  );
}
