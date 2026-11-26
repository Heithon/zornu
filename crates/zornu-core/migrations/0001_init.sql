-- 1. 资产主表（六角色 x 五形态统一存储，工作流作为 role = 'template'、AI 技能规范作为 role = 'skill' 入库）
CREATE TABLE IF NOT EXISTS assets (
    search_id       INTEGER PRIMARY KEY,               -- 与 FTS5 共享稳定的 rowid
    uid             TEXT NOT NULL UNIQUE,              -- "{id}@{version}"
    id              TEXT NOT NULL,                     -- 语义 ID, 如 "tmpl-rain-chase-workflow"
    version         TEXT NOT NULL,                     -- SemVer, 如 "1.0.0"
    name            TEXT NOT NULL,
    role            TEXT NOT NULL CHECK (role IN ('material', 'template', 'skill', 'generator', 'controller', 'tool')),
    form            TEXT NOT NULL CHECK (form IN ('solid', 'kit', 'blueprint', 'preset', 'connector')),
    modality        TEXT NOT NULL CHECK (modality IN ('3d', '2d', 'audio', 'video', 'code', 'doc')),
    category        TEXT NOT NULL CHECK (category IN ('角色与物体', '环境与材质', '动作与表演', '镜头与视觉', '声音与文字', '制作与工具')),
    summary         TEXT NOT NULL,
    manifest_json   TEXT NOT NULL,                     -- 完整 asset.json 原文
    storage_path    TEXT NOT NULL,                     -- 相对 ~/.zornu/store/ 路径
    content_hash    TEXT NOT NULL,                     -- 包内文件聚合 BLAKE3
    parent_uid      TEXT,                              -- preset 关联的父资产或派生来源 "{id}@{version}"
    auth_provider   TEXT,                              -- connector 依赖的系统密钥服务标识
    created_at      INTEGER NOT NULL,
    UNIQUE(id, version)
);

CREATE INDEX idx_assets_filter ON assets(role, form, category, modality);
CREATE INDEX idx_assets_role ON assets(role);           -- 单角色查询可按行号直接分页
CREATE UNIQUE INDEX idx_assets_id_ver_nocase ON assets(id COLLATE NOCASE, version COLLATE NOCASE);

-- 2. 标准分面标签词表与多对多关联表
CREATE TABLE IF NOT EXISTS controlled_tags (
    tag             TEXT PRIMARY KEY,                  -- 强制 "{facet}:{value}", 如 "题材:交通载具"
    facet           TEXT NOT NULL CHECK (facet IN ('题材', '风格', '氛围', '特性')),
    usage_count     INTEGER NOT NULL DEFAULT 0,
    is_builtin      INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS asset_tags (
    asset_uid       TEXT NOT NULL REFERENCES assets(uid) ON DELETE CASCADE,
    tag             TEXT NOT NULL REFERENCES controlled_tags(tag) ON DELETE CASCADE,
    PRIMARY KEY (asset_uid, tag)
);
CREATE INDEX idx_asset_tags_tag ON asset_tags(tag, asset_uid);

CREATE TABLE tag_aliases (
    alias TEXT PRIMARY KEY,
    tag   TEXT NOT NULL REFERENCES controlled_tags(tag) ON DELETE CASCADE
);

CREATE TRIGGER asset_tags_added AFTER INSERT ON asset_tags BEGIN
    UPDATE controlled_tags SET usage_count = usage_count + 1 WHERE tag = NEW.tag;
END;
CREATE TRIGGER asset_tags_removed AFTER DELETE ON asset_tags BEGIN
    UPDATE controlled_tags SET usage_count = usage_count - 1 WHERE tag = OLD.tag;
END;

-- 3. FTS5 全文索引。short_text 在相邻字符间插入空格，使一、二字也能生成 trigram。
CREATE VIRTUAL TABLE IF NOT EXISTS assets_fts USING fts5(
    uid UNINDEXED,
    id,
    name,
    summary,
    tags_text,
    short_text,
    tokenize = 'trigram'
);

-- 4. 本地多项目索引注册表（监听外部项目目录中的 zornu.json）
CREATE TABLE IF NOT EXISTS projects (
    id                   TEXT PRIMARY KEY,             -- 项目稳定 ID, 如 "proj_rain_robot_film"
    name                 TEXT NOT NULL,
    project_type         TEXT NOT NULL CHECK (project_type IN ('video', 'game', 'hybrid')),
    workspace_dir        TEXT NOT NULL UNIQUE,         -- 规范化后的本地项目根绝对路径
    dir_status           TEXT NOT NULL DEFAULT 'online' CHECK (dir_status IN ('online', 'missing')),
    manifest_json        TEXT NOT NULL,                -- 最近一次成功解析的完整 zornu.json 快照
    unread_checkpoint_id TEXT,                         -- Agent 主动推送但前端尚未切入阅读的最新节点 ID
    updated_at           INTEGER NOT NULL
);

-- 5. 项目关联资产追踪表（统一追踪工作台待复制选片与已物理复制资产的对账状态）
CREATE TABLE IF NOT EXISTS project_assets (
    project_id      TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE ON UPDATE CASCADE,
    asset_uid       TEXT NOT NULL,                     -- "{id}@{version}"
    copied_to       TEXT NOT NULL DEFAULT '',          -- pending 时为空串 ''，copied 时为项目内相对路径如 "scripts/vehicle/"
    state           TEXT NOT NULL CHECK (state IN ('pending', 'copied')),
    source_hash     TEXT,                              -- copied 瞬间的目录聚合 BLAKE3
    drift_status    TEXT CHECK (drift_status IN ('clean', 'modified', 'missing')),
    note            TEXT,
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (project_id, asset_uid, copied_to)
);
CREATE INDEX idx_project_assets_uid ON project_assets(asset_uid, project_id);

-- 6. 多模态精准批注表（与 <workspace_dir>/.zornu/feedback/ 双图文件联动）
CREATE TABLE IF NOT EXISTS feedback_notes (
    id                  TEXT PRIMARY KEY,              -- "ann_<ulid>"
    project_id          TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE ON UPDATE CASCADE,
    checkpoint_id       TEXT NOT NULL,                 -- 归属阶段节点 ID, 如 "cp_04"
    item_id             TEXT NOT NULL,                 -- 归属交付物 ID, 如 "it_vid" / "it_kf2"
    seq_num             INTEGER NOT NULL,              -- 节点内递增标号 #1, #2, #3...
    anchor_json         TEXT NOT NULL,                 -- 强类型 FeedbackAnchor 序列化 JSON (坐标/帧号/时间段/色值/Mesh+XYZ)
    raw_snapshot_rel    TEXT,                          -- 原图或原视频暂停帧相对路径 (.zornu/feedback/...)
    marked_snapshot_rel TEXT,                          -- 带编号红框合成图相对路径 (.zornu/feedback/...)
    note                TEXT NOT NULL DEFAULT '',      -- 用户针对该标记填写的修改要求
    status              TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved')),
    created_at          INTEGER NOT NULL
);
CREATE INDEX idx_feedback_cp ON feedback_notes(project_id, checkpoint_id, seq_num);

-- 7. 外部服务 API 密钥配置表（严禁存储任何密钥明文！实际密钥仅存系统密钥库）
CREATE TABLE IF NOT EXISTS credential_providers (
    provider        TEXT PRIMARY KEY,                  -- 如 "elevenlabs", "suno"
    display_name    TEXT NOT NULL,
    fields_schema   TEXT NOT NULL,
    handshake_spec  TEXT,
    status          TEXT NOT NULL DEFAULT 'unconfigured' CHECK (status IN ('unconfigured', 'configured', 'verified', 'invalid')),
    last_checked_at INTEGER
);

CREATE TRIGGER assets_removed AFTER DELETE ON assets BEGIN
    DELETE FROM assets_fts WHERE rowid = OLD.search_id;
END;

WITH seed(tag) AS (VALUES
    ('题材:自然'), ('题材:城市'), ('题材:生活物品'), ('题材:交通载具'), ('题材:工业机械'),
    ('风格:写实'), ('风格:赛博朋克'), ('风格:中式古风'), ('风格:三渲二'), ('风格:低多边形'),
    ('氛围:雨夜'), ('氛围:晴朗午后'), ('氛围:悬疑压抑'), ('氛围:轻松欢快'),
    ('特性:模块化'), ('特性:无缝循环'), ('特性:已绑骨骼'), ('特性:低面数游戏可用'), ('特性:支持烘焙'), ('特性:支持批处理')
)
INSERT INTO controlled_tags(tag, facet, is_builtin)
SELECT tag, substr(tag, 1, instr(tag, ':') - 1), 1 FROM seed;

INSERT INTO tag_aliases(alias, tag) VALUES ('题材:日常跑车', '题材:交通载具');
