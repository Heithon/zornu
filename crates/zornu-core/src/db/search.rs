use rusqlite::{Connection, params_from_iter, types::Value};
use serde::Serialize;
use zornu_types::{AssetForm, AssetRole, AssetSummary, Category, ControlledTag, Modality};

use super::{RESOLVE_TAGS, Result, short_fts_text};

#[derive(Debug)]
pub enum Selection<T> {
    Is(T),
    Any(Vec<T>),
    All(Vec<T>),
    Exclude(Vec<T>),
}

#[derive(Debug)]
pub enum AssetFilter {
    Role(Selection<AssetRole>),
    Form(Selection<AssetForm>),
    Modality(Selection<Modality>),
    Category(Selection<Category>),
    /// 每条条件使用完整分面标签。不同分面可各自选择匹配方式。
    Tags(Selection<ControlledTag>),
    /// 任一项目中存在该版本的 pending 或 copied 记录即为 true。
    ProjectUse(Selection<bool>),
}

#[derive(Debug, Default)]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

#[derive(Debug)]
pub struct AssetQuery {
    pub text: String,
    pub filters: Vec<AssetFilter>,
    pub match_mode: MatchMode,
    pub limit: u32,
    pub offset: u32,
}

impl Default for AssetQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            filters: Vec::new(),
            match_mode: MatchMode::All,
            limit: 50,
            offset: 0,
        }
    }
}

enum Field {
    Scalar(&'static str),
    Tags,
}

fn condition<T: Serialize>(
    field: Field,
    selection: &Selection<T>,
    bindings: &mut Vec<Value>,
) -> Result<Option<String>> {
    use Selection::{All, Any, Exclude, Is};
    let values = match selection {
        Is(value) => std::slice::from_ref(value),
        Any(values) | All(values) | Exclude(values) => values.as_slice(),
    };
    if values.is_empty() {
        return Ok(None);
    }
    bindings.push(Value::Text(serde_json::to_string(values)?));
    let membership = match selection {
        Is(_) | Any(_) | All(_) => "IN",
        Exclude(_) => "NOT IN",
    };
    let sql = match (field, selection) {
        (Field::Scalar(column), Is(_)) => format!("{column} = json_extract(?, '$[0]')"),
        (Field::Scalar(column), All(_)) => {
            format!("NOT EXISTS (SELECT 1 FROM json_each(?) WHERE value <> {column})")
        }
        (Field::Scalar(column), Any(_) | Exclude(_)) => {
            format!("{column} {membership} (SELECT value FROM json_each(?))")
        }
        (Field::Tags, All(_)) => format!(
            "NOT EXISTS (WITH wanted AS MATERIALIZED ({RESOLVE_TAGS})
              SELECT 1 FROM wanted WHERE NOT EXISTS
                (SELECT 1 FROM asset_tags t WHERE t.asset_uid = a.uid AND t.tag = wanted.tag))"
        ),
        (Field::Tags, Is(_) | Any(_) | Exclude(_)) => format!(
            "a.uid {membership} (SELECT asset_uid FROM asset_tags WHERE tag IN ({RESOLVE_TAGS}))"
        ),
    };
    Ok(Some(sql))
}

fn fts_match_expr(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split_whitespace()
        .map(|term| {
            let (columns, phrase) = if term.chars().take(3).count() < 3 {
                ("short_text", short_fts_text(term))
            } else {
                ("{id name summary tags_text}", term.to_owned())
            };
            format!("({columns} : \"{}\")", phrase.replace('"', "\"\""))
        })
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}

/// 关键词按空白切分后同时必选，分面之间按 match_mode 组合。分页按资产写入顺序排列。
pub fn search(conn: &Connection, query: &AssetQuery) -> Result<Vec<AssetSummary>> {
    let mut sql = String::from(
        "SELECT json_object('id', a.id, 'version', a.version, 'name', a.name,
                            'role', a.role, 'form', a.form, 'modality', a.modality,
                            'category', a.category, 'summary', a.summary,
                            'project_count', (SELECT count(DISTINCT project_id) FROM project_assets WHERE asset_uid = a.uid),
                            'tags', json((SELECT json_group_array(tag ORDER BY tag)
                                FROM asset_tags WHERE asset_uid = a.uid)))",
    );
    let mut predicates = Vec::new();
    let mut bindings = Vec::new();
    let order = if let Some(fts_expr) = fts_match_expr(&query.text) {
        sql.push_str(" FROM assets_fts JOIN assets a ON a.search_id = assets_fts.rowid");
        predicates.push("assets_fts MATCH ?".to_owned());
        bindings.push(Value::Text(fts_expr));
        "assets_fts.rowid"
    } else {
        sql.push_str(" FROM assets a");
        "a.search_id"
    };

    let mut filters = Vec::new();
    for filter in &query.filters {
        let expr = match filter {
            AssetFilter::Role(s) => condition(Field::Scalar("a.role"), s, &mut bindings)?,
            AssetFilter::Form(s) => condition(Field::Scalar("a.form"), s, &mut bindings)?,
            AssetFilter::Modality(s) => condition(Field::Scalar("a.modality"), s, &mut bindings)?,
            AssetFilter::Category(s) => condition(Field::Scalar("a.category"), s, &mut bindings)?,
            AssetFilter::Tags(s) => condition(Field::Tags, s, &mut bindings)?,
            AssetFilter::ProjectUse(s) => condition(
                Field::Scalar("EXISTS (SELECT 1 FROM project_assets p WHERE p.asset_uid = a.uid)"),
                s,
                &mut bindings,
            )?,
        };
        if let Some(expr) = expr {
            filters.push(expr);
        }
    }
    if !filters.is_empty() {
        let joiner = match query.match_mode {
            MatchMode::All => " AND ",
            MatchMode::Any => " OR ",
        };
        predicates.push(format!("({})", filters.join(joiner)));
    }
    if !predicates.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&predicates.join(" AND "));
    }
    sql.push_str(&format!(" ORDER BY {order} LIMIT ? OFFSET ?"));
    bindings.push(Value::Integer(query.limit.into()));
    bindings.push(Value::Integer(query.offset.into()));

    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(bindings))?;
    let mut summaries = Vec::new();
    while let Some(row) = rows.next()? {
        summaries.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
    }
    Ok(summaries)
}
