import { useEffect, useRef, useState } from 'react';
import { Table } from 'antd';

function readPaginationState(stateKey) {
  if (!stateKey) return null;
  try {
    const saved = JSON.parse(sessionStorage.getItem(stateKey) || 'null');
    if (saved && Number.isInteger(saved.page) && saved.page > 0 && Number.isInteger(saved.pageSize) && saved.pageSize > 0) return saved;
  } catch { /* 忽略无效或不可用的会话存储 */ }
  return null;
}

/**
 * 统一表格：在 antd Table 之上补充分页状态管理。
 * - resetKey 变化（筛选条件变化）时回到第 1 页，避免停留在空白页；
 * - 用户切换每页数量后重置到第 1 页；
 * - 默认 tableLayout="fixed"，让长文本在单元格内换行而不是撑宽容器。
 */
export default function DataTable({ pagination, empty, tableLayout, locale, virtual, scroll, ...props }: any) {
  const [initialState] = useState(() => readPaginationState(pagination?.stateKey));
  const [page, setPage] = useState(initialState?.page || pagination?.current || 1);
  const [pageSize, setPageSize] = useState(initialState?.pageSize || pagination?.pageSize || 20);
  const resetKey = pagination === false ? undefined : pagination?.resetKey;
  const stateKey = pagination === false ? undefined : pagination?.stateKey;
  const paginationOptions = pagination === false ? {} : { ...pagination };
  delete paginationOptions.resetKey;
  delete paginationOptions.stateKey;
  const previousResetKey = useRef(resetKey);

  useEffect(() => {
    if (previousResetKey.current !== resetKey) setPage(1);
    previousResetKey.current = resetKey;
  }, [resetKey]);

  useEffect(() => {
    if (!stateKey) return;
    try { sessionStorage.setItem(stateKey, JSON.stringify({ page, pageSize })); } catch { /* 存储不可用时保持内存分页 */ }
  }, [page, pageSize, stateKey]);

  const mergedPagination = pagination === false ? false : {
    ...paginationOptions,
    current: page,
    pageSize,
    pageSizeOptions: pagination?.pageSizeOpts,
    showSizeChanger: pagination?.showSizeChanger ? { showSearch: false, 'aria-label': '每页条数' } : false,
    // Ant 的响应式分页会在窄屏收敛页码；保留每页数量选择，移除易溢出的“跳至”输入框。
    showQuickJumper: false,
    hideOnSinglePage: true,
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
      size={props.size ?? 'small'}
      virtual={virtual}
      scroll={virtual ? { x: 'max-content', y: 480, ...(scroll || {}) } : scroll}
      tableLayout={tableLayout ?? 'fixed'}
      pagination={mergedPagination}
      locale={empty ? { emptyText: empty, ...(locale || {}) } : locale}
    />
  );
}
