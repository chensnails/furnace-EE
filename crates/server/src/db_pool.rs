//! 轻量 SQLite 连接池：WAL 模式下允许多个读连接与一个写连接并行，
//! 避免所有请求共用一把 `Mutex<Connection>` 时单条慢查询阻塞全站。
//!
//! 用标准库 Condvar 维护空闲槽位，不引入新依赖；`lock()` 返回与 `MutexGuard`
//! 相同用法的 RAII 连接句柄，离开作用域自动归还。内存数据库（单元测试）退化为单连接。

use crate::error::ApiError;
use rusqlite::Connection;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

const DEFAULT_POOL_SIZE: usize = 4;

#[derive(Debug)]
pub struct DbPoolError(pub String);

#[derive(Clone)]
pub struct DbPool {
    inner: Arc<DbPoolInner>,
}

struct DbPoolInner {
    slots: Vec<Mutex<Option<Connection>>>,
    idle: Mutex<Vec<usize>>,
    ready: Condvar,
}

pub struct PooledConnection {
    inner: Arc<DbPoolInner>,
    index: usize,
    connection: Option<Connection>,
}

impl DbPool {
    /// 接管已初始化（含迁移）的主连接，并按文件路径补齐其余连接。
    pub fn new(connection: Connection, size: Option<usize>) -> Result<Self, ApiError> {
        let path: Option<PathBuf> = connection
            .path()
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let size = if path.is_some() {
            size.unwrap_or(DEFAULT_POOL_SIZE).clamp(1, 8)
        } else {
            1
        };
        let mut slots = vec![Mutex::new(Some(connection))];
        if let Some(path) = path {
            for _ in 1..size {
                let extra = Connection::open(&path)?;
                crate::db::configure(&extra)?;
                slots.push(Mutex::new(Some(extra)));
            }
        }
        Ok(Self {
            inner: Arc::new(DbPoolInner {
                slots,
                idle: Mutex::new((0..size).collect()),
                ready: Condvar::new(),
            }),
        })
    }

    /// 取得一条空闲连接；全部占用时等待直到有连接归还。
    /// 为兼容既有调用点，接口与 `Mutex<Connection>::lock()` 一致。
    pub fn lock(&self) -> Result<PooledConnection, DbPoolError> {
        let mut idle = self
            .inner
            .idle
            .lock()
            .map_err(|_| DbPoolError("连接池空闲队列已失效".into()))?;
        let index = loop {
            if let Some(index) = idle.pop() {
                break index;
            }
            idle = self
                .inner
                .ready
                .wait(idle)
                .map_err(|_| DbPoolError("连接池等待被中断".into()))?;
        };
        let mut slot = self.inner.slots[index]
            .lock()
            .map_err(|_| DbPoolError("数据库连接已失效".into()))?;
        let connection = slot
            .take()
            .ok_or_else(|| DbPoolError("数据库连接槽位为空".into()))?;
        // 注意：此处先释放 slot 锁再归还 idle，避免与 Drop 中的加锁顺序形成死锁。
        drop(slot);
        Ok(PooledConnection {
            inner: Arc::clone(&self.inner),
            index,
            connection: Some(connection),
        })
    }

    #[cfg(test)]
    pub fn size(&self) -> usize {
        self.inner.slots.len()
    }
}

impl Deref for PooledConnection {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.connection.as_ref().expect("连接已归还")
    }
}

impl DerefMut for PooledConnection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.connection.as_mut().expect("连接已归还")
    }
}

impl Drop for PooledConnection {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take()
            && let Ok(mut slot) = self.inner.slots[self.index].lock()
        {
            *slot = Some(connection);
        }
        if let Ok(mut idle) = self.inner.idle.lock() {
            idle.push(self.index);
            self.inner.ready.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 连接池并发归还且复用连接() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("pool.db");
        let primary = crate::db::open(&path).unwrap();
        let pool = DbPool::new(primary, Some(3)).unwrap();
        assert_eq!(pool.size(), 3);
        {
            let conn = pool.lock().unwrap();
            conn.execute_batch("CREATE TABLE IF NOT EXISTS pool_probe(id INTEGER)")
                .unwrap();
        }
        let handles: Vec<_> = (0..12)
            .map(|_| {
                let pool = pool.clone();
                std::thread::spawn(move || {
                    let conn = pool.lock().unwrap();
                    let count: i64 = conn
                        .query_row("SELECT count(*) FROM pool_probe", [], |r| r.get(0))
                        .unwrap();
                    count
                })
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap(), 0);
        }
        assert_eq!(
            pool.lock()
                .unwrap()
                .pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
    }

    #[test]
    fn 内存数据库退化为单连接且不会死锁() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("CREATE TABLE t(id INTEGER)")
            .unwrap();
        let pool = DbPool::new(connection, None).unwrap();
        assert_eq!(pool.size(), 1);
        {
            let first = pool.lock().unwrap();
            first.execute("INSERT INTO t VALUES(1)", []).unwrap();
        }
        let conn = pool.lock().unwrap();
        assert_eq!(
            conn.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
}
