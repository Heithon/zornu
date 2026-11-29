//! SQLite 资产索引。每个调用方持有自己的连接，写事务同时维护资产、标签和全文索引。

mod search;
pub use search::{AssetFilter, AssetQuery, MatchMode, Selection, search, stats};

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, TransactionBehavior, params};
use thiserror::Error;
use zornu_types::{AssetManifest, BoundaryError, ControlledTag, TagFacet};

#[derive(Debug, Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Tag(#[from] BoundaryError),
    #[error("无法确定 ZORNU 数据目录")]
    MissingHome,
    #[error("数据库未启用 WAL，当前日志模式为 {0}")]
    JournalMode(String),
    #[error("不支持的 ZORNU 数据库版本 {0}")]
    SchemaVersion(i64),
    #[error("资产 {0} 的此版本已有不同的清单或内容")]
    VersionConflict(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

/// 打开 ZORNU_HOME/zornu.db，默认数据目录为 ~/.zornu。
pub fn open() -> Result<Connection> {
    open_in(&data_home()?)
}

pub fn data_home() -> Result<PathBuf> {
    match env::var_os("ZORNU_HOME") {
        Some(path) if path.is_empty() => Err(DbError::MissingHome),
        Some(path) => Ok(path.into()),
        None => Ok(env::home_dir().ok_or(DbError::MissingHome)?.join(".zornu")),
    }
}

/// 在指定数据目录中打开连接，首次打开时原子安装迁移与内置标签。
pub fn open_in(home: &Path) -> Result<Connection> {
    fs::create_dir_all(home)?;
    // Concurrent first openers can both hold a read lock while upgrading to WAL.
    // SQLite skips its busy handler for that deadlock. Serialize setup across processes.
    let setup = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("zornu.db.init.lock"))?;
    setup.lock()?;
    let mut conn = Connection::open(home.join("zornu.db"))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if mode != "wal" {
        return Err(DbError::JournalMode(mode));
    }
    // The mixed search working set includes manifest pages, tag links and FTS postings.
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA cache_size = -8192;",
    )?;
    match conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? {
        2 => {}
        version @ (0 | 1) => {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if version == 0 {
                tx.execute_batch(include_str!("../migrations/0001_init.sql"))?;
            }
            tx.execute_batch(include_str!("../migrations/0002_projects.sql"))?;
            tx.pragma_update(None, "user_version", 2)?;
            tx.commit()?;
        }
        other => return Err(DbError::SchemaVersion(other)),
    }
    Ok(conn)
}

// The parameter is a JSON array of facet-qualified tag strings.
const RESOLVE_TAGS: &str = "SELECT DISTINCT coalesce(s.tag, j.value) AS tag
    FROM json_each(?) AS j LEFT JOIN tag_aliases AS s ON s.alias = j.value";

// “骑楼”编码为“ 骑 楼 ”，使单字和双字都可以用同一个 trigram 索引查找。
fn short_fts_text(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len() * 2 + 1);
    spaced.push(' ');
    for ch in text.chars() {
        spaced.push(ch);
        spaced.push(' ');
    }
    spaced
}

/// 在导入边界解析 asset.json，保留清单原文。同一不可变版本的相同输入可重复提交。
pub fn index_asset(conn: &mut Connection, manifest: &str, content_hash: &str) -> Result<()> {
    let asset: AssetManifest = serde_json::from_str(manifest)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    index_manifest(&tx, &asset, manifest, content_hash)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn index_manifest(
    tx: &rusqlite::Transaction<'_>,
    asset: &AssetManifest,
    manifest: &str,
    content_hash: &str,
) -> Result<()> {
    let uid = format!("{}@{}", asset.id, asset.version);
    let storage_path = format!("{}/{}", asset.id, asset.version);
    let inserted = tx
        .prepare_cached(
            "INSERT INTO assets(uid, id, version, name, role, form, modality, category, summary,
                                manifest_json, storage_path, content_hash, parent_uid, auth_provider, created_at)
             VALUES (?1, ?2->>'id', ?2->>'version', ?2->>'name', ?2->>'role', ?2->>'form',
                     ?2->>'modality', ?2->>'category', ?2->>'summary', ?2, ?3, ?4,
                     ?2->>'parent_uid', json_extract(?2, '$.auth.provider'), unixepoch())
             ON CONFLICT DO NOTHING",
        )?
        .execute(params![uid, manifest, storage_path, content_hash])?;
    if inserted == 0 {
        let (saved_uid, saved_hash, saved_manifest): (String, String, String) = tx.query_row(
            "SELECT uid, content_hash, manifest_json FROM assets WHERE lower(uid) = lower(?1)",
            [&uid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if saved_uid != uid
            || saved_hash != content_hash
            || saved_manifest.replace("\r\n", "\n") != manifest.replace("\r\n", "\n")
        {
            return Err(DbError::VersionConflict(uid));
        }
    } else {
        let search_id = tx.last_insert_rowid();
        let raw_tags = serde_json::to_string(&asset.tags)?;
        let tag_query = format!(
            "WITH resolved AS ({RESOLVE_TAGS}),
                  searchable AS (SELECT tag AS term FROM resolved UNION SELECT value AS term FROM json_each(?))
             SELECT coalesce((SELECT json_group_array(tag) FROM resolved), '[]'),
                    coalesce((SELECT group_concat(term, ' ') FROM searchable), '')"
        );
        let (tags, tags_text): (String, String) = tx
            .prepare_cached(&tag_query)?
            .query_row(params![raw_tags, raw_tags], |r| Ok((r.get(0)?, r.get(1)?)))?;
        tx.prepare_cached(
            "INSERT INTO controlled_tags(tag, facet)
             SELECT value, substr(value, 1, instr(value, ':') - 1) FROM json_each(?1) WHERE true
             ON CONFLICT(tag) DO NOTHING",
        )?
        .execute([&tags])?;
        tx.prepare_cached(
            "INSERT INTO asset_tags(asset_uid, tag) SELECT ?1, value FROM json_each(?2)",
        )?
        .execute(params![uid, tags])?;
        tx.prepare_cached(
            "INSERT INTO assets_fts(rowid, uid, id, name, summary, tags_text, short_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?
        .execute(params![
            search_id,
            uid,
            asset.id,
            asset.name,
            asset.summary,
            tags_text,
            short_fts_text(&format!(
                "{}\n{}\n{}\n{tags_text}",
                asset.id, asset.name, asset.summary
            ))
        ])?;
    }
    Ok(())
}

/// 在原地编辑资产元数据或文档后，同步刷新 `assets`、受控标签关联与 `assets_fts` 索引。
pub(crate) fn update_indexed_manifest(
    tx: &rusqlite::Transaction<'_>,
    search_id: i64,
    asset: &AssetManifest,
    manifest: &str,
    content_hash: &str,
) -> Result<()> {
    let uid = format!("{}@{}", asset.id, asset.version);
    tx.execute(
        "UPDATE assets
         SET name = ?2->>'name',
             role = ?2->>'role',
             category = ?2->>'category',
             summary = ?2->>'summary',
             manifest_json = ?2,
             content_hash = ?3
         WHERE uid = ?1",
        params![uid, manifest, content_hash],
    )?;
    tx.execute("DELETE FROM asset_tags WHERE asset_uid = ?1", [&uid])?;

    let raw_tags = serde_json::to_string(&asset.tags)?;
    let tag_query = format!(
        "WITH resolved AS ({RESOLVE_TAGS}),
              searchable AS (SELECT tag AS term FROM resolved UNION SELECT value AS term FROM json_each(?))
         SELECT coalesce((SELECT json_group_array(tag) FROM resolved), '[]'),
                coalesce((SELECT group_concat(term, ' ') FROM searchable), '')"
    );
    let (tags, tags_text): (String, String) = tx
        .prepare_cached(&tag_query)?
        .query_row(params![raw_tags, raw_tags], |r| Ok((r.get(0)?, r.get(1)?)))?;
    tx.prepare_cached(
        "INSERT INTO controlled_tags(tag, facet)
         SELECT value, substr(value, 1, instr(value, ':') - 1) FROM json_each(?1) WHERE true
         ON CONFLICT(tag) DO NOTHING",
    )?
    .execute([&tags])?;
    tx.prepare_cached(
        "INSERT INTO asset_tags(asset_uid, tag) SELECT ?1, value FROM json_each(?2)",
    )?
    .execute(params![uid, tags])?;

    tx.execute("DELETE FROM assets_fts WHERE rowid = ?1", [search_id])?;
    tx.prepare_cached(
        "INSERT INTO assets_fts(rowid, uid, id, name, summary, tags_text, short_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        search_id,
        uid,
        asset.id,
        asset.name,
        asset.summary,
        tags_text,
        short_fts_text(&format!(
            "{}\n{}\n{}\n{tags_text}",
            asset.id, asset.name, asset.summary
        ))
    ])?;
    Ok(())
}

/// 列出分面标签词条（`builtin_only = true` 仅返回官方标准词表，否则包含当前库内已使用的扩展标签），先按使用量再按名称排序。
pub fn list_tags(
    conn: &Connection,
    facet: Option<TagFacet>,
    builtin_only: bool,
) -> Result<Vec<ControlledTag>> {
    let facet = facet.map(|f| serde_json::to_string(&f)).transpose()?;
    let mut stmt = conn.prepare_cached(
        "SELECT tag FROM controlled_tags
         WHERE (?1 IS NULL OR facet = json_extract(?1, '$'))
           AND (is_builtin = 1 OR (?2 = 0 AND usage_count > 0))
         ORDER BY usage_count DESC, tag",
    )?;
    let rows = stmt.query_map(params![facet, builtin_only], |r| r.get::<_, String>(0))?;
    rows.map(|row| Ok(ControlledTag::try_from(row?)?)).collect()
}

/// 读取同义标签映射表（alias -> 标准受控词条），用于工作台导入时实时展示同义词归并。
pub fn list_tag_aliases(conn: &Connection) -> Result<BTreeMap<String, ControlledTag>> {
    let mut stmt = conn.prepare_cached("SELECT alias, tag FROM tag_aliases ORDER BY alias")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (alias, tag) = row?;
        out.insert(alias, ControlledTag::try_from(tag)?);
    }
    Ok(out)
}
