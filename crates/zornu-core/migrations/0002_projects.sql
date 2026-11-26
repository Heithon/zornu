ALTER TABLE project_assets ADD COLUMN working_hash TEXT;
UPDATE project_assets SET working_hash=source_hash WHERE drift_status='clean';
CREATE UNIQUE INDEX feedback_sequence ON feedback_notes(project_id, checkpoint_id, seq_num);

-- 同步进程和独立 CLI 都在业务写事务中发出事件，观察者从已提交的序列读取。
CREATE TABLE project_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    event TEXT NOT NULL
);

-- 只有尚未提交的双图写入占用一行。项目信任域中的文件不能指定恢复目标。
CREATE TABLE feedback_writes (
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    checkpoint_id TEXT NOT NULL,
    seq_num INTEGER NOT NULL,
    id TEXT NOT NULL,
    raw_hash TEXT NOT NULL,
    marked_hash TEXT NOT NULL
);
