use std::collections::BTreeMap;

use rusqlite::{Connection, params_from_iter, types::Value};
use serde::Serialize;
pub use zornu_types::{AssetFilter, MatchMode, Selection};
use zornu_types::{AssetRole, AssetStats, AssetSummary, ControlledTag, TagFacet};

use super::{RESOLVE_TAGS, Result, short_fts_text};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum FacetGroup {
    Role,
    Form,
    Modality,
    Category,
    ProjectUse,
    Tag(TagFacet),
}

fn tag_group(selection: &Selection<ControlledTag>) -> Option<FacetGroup> {
    let values = match selection {
        Selection::Is(v) => std::slice::from_ref(v),
        Selection::Any(v) | Selection::All(v) | Selection::Exclude(v) => v.as_slice(),
    };
    let first = values.first()?.facet();
    values
        .iter()
        .all(|t| t.facet() == first)
        .then_some(FacetGroup::Tag(first))
}

fn filter_group(filter: &AssetFilter) -> Option<FacetGroup> {
    match filter {
        AssetFilter::Role(_) => Some(FacetGroup::Role),
        AssetFilter::Form(_) => Some(FacetGroup::Form),
        AssetFilter::Modality(_) => Some(FacetGroup::Modality),
        AssetFilter::Category(_) => Some(FacetGroup::Category),
        AssetFilter::ProjectUse(_) => Some(FacetGroup::ProjectUse),
        AssetFilter::Tags(s) => tag_group(s),
    }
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

struct QueryParts {
    from: &'static str,
    order: &'static str,
    predicates: Vec<String>,
    bindings: Vec<Value>,
}

fn build_parts(query: &AssetQuery, skip: Option<FacetGroup>) -> Result<QueryParts> {
    let mut predicates = Vec::new();
    let mut bindings = Vec::new();
    let (from, order) = if let Some(fts_expr) = fts_match_expr(&query.text) {
        predicates.push("assets_fts MATCH ?".to_owned());
        bindings.push(Value::Text(fts_expr));
        (
            "assets_fts JOIN assets a ON a.search_id = assets_fts.rowid",
            "assets_fts.rowid",
        )
    } else {
        ("assets a", "a.search_id")
    };

    let mut filters = Vec::new();
    for filter in &query.filters {
        if skip.is_some() && filter_group(filter) == skip {
            continue;
        }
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
    Ok(QueryParts {
        from,
        order,
        predicates,
        bindings,
    })
}

fn where_clause(predicates: &[String]) -> String {
    if predicates.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", predicates.join(" AND "))
    }
}

/// 关键词按空白切分后同时必选，分面之间按 match_mode 组合。分页按资产写入顺序排列。
pub fn search(conn: &Connection, query: &AssetQuery) -> Result<Vec<AssetSummary>> {
    let mut parts = build_parts(query, None)?;
    let clause = where_clause(&parts.predicates);
    let sql = format!(
        "SELECT json_object('id', a.id, 'version', a.version, 'name', a.name,
                            'role', a.role, 'form', a.form, 'modality', a.modality,
                            'category', a.category, 'summary', a.summary,
                            'project_count', (SELECT count(DISTINCT project_id) FROM project_assets WHERE asset_uid = a.uid),
                            'tags', json((SELECT json_group_array(tag ORDER BY tag)
                                FROM asset_tags WHERE asset_uid = a.uid)))
         FROM {}{clause} ORDER BY {} LIMIT ? OFFSET ?",
        parts.from, parts.order
    );
    parts.bindings.push(Value::Integer(query.limit.into()));
    parts.bindings.push(Value::Integer(query.offset.into()));

    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(parts.bindings))?;
    let mut summaries = Vec::new();
    while let Some(row) = rows.next()? {
        summaries.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
    }
    Ok(summaries)
}

fn insert_grouped(
    conn: &Connection,
    sql: &str,
    bindings: Vec<Value>,
    prefix: &str,
    facets: &mut BTreeMap<String, u32>,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(sql)?;
    let mut rows = stmt.query(params_from_iter(bindings))?;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let count: u32 = row.get(1)?;
        facets.insert(format!("{prefix}:{key}"), count);
    }
    Ok(())
}

/// 聚合资产库总量、角色分布、当前检索命中总数与 9 维级联筛选计数。
pub fn stats(conn: &Connection, query: &AssetQuery) -> Result<AssetStats> {
    let total: u32 = conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0))?;
    let mut by_role = BTreeMap::new();
    {
        let mut stmt = conn.prepare_cached("SELECT role, count(*) FROM assets GROUP BY role")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let role: AssetRole = serde_json::from_value(serde_json::Value::String(row.get(0)?))?;
            by_role.insert(role, row.get(1)?);
        }
    }

    let matched_parts = build_parts(query, None)?;
    let matched_sql = format!(
        "SELECT count(*) FROM {}{}",
        matched_parts.from,
        where_clause(&matched_parts.predicates)
    );
    let matched: u32 = conn
        .prepare_cached(&matched_sql)?
        .query_row(params_from_iter(matched_parts.bindings), |r| r.get(0))?;

    let mut facets = BTreeMap::new();
    for (group, prefix, col) in [
        (FacetGroup::Role, "role", "a.role"),
        (FacetGroup::Form, "form", "a.form"),
        (FacetGroup::Modality, "mod", "a.modality"),
        (FacetGroup::Category, "cat", "a.category"),
    ] {
        let parts = build_parts(query, Some(group))?;
        let sql = format!(
            "SELECT {col}, count(*) FROM {}{} GROUP BY {col}",
            parts.from,
            where_clause(&parts.predicates)
        );
        insert_grouped(conn, &sql, parts.bindings, prefix, &mut facets)?;
    }

    {
        let parts = build_parts(query, Some(FacetGroup::ProjectUse))?;
        let sql = format!(
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM project_assets p WHERE p.asset_uid = a.uid)
                    THEN 'mounted' ELSE 'unmounted' END AS k, count(*)
             FROM {}{} GROUP BY k",
            parts.from,
            where_clause(&parts.predicates)
        );
        insert_grouped(conn, &sql, parts.bindings, "project", &mut facets)?;
    }

    for (facet, name) in [
        (TagFacet::Domain, "题材"),
        (TagFacet::Style, "风格"),
        (TagFacet::Mood, "氛围"),
        (TagFacet::Spec, "特性"),
    ] {
        let mut parts = build_parts(query, Some(FacetGroup::Tag(facet)))?;
        parts.predicates.push("ct.facet = ?".to_owned());
        parts.bindings.push(Value::Text(name.to_owned()));
        let sql = format!(
            "SELECT t.tag, count(*) FROM {}
             JOIN asset_tags t ON t.asset_uid = a.uid
             JOIN controlled_tags ct ON ct.tag = t.tag{}
             GROUP BY t.tag",
            parts.from,
            where_clause(&parts.predicates)
        );
        insert_grouped(conn, &sql, parts.bindings, "tag", &mut facets)?;
    }

    Ok(AssetStats {
        total,
        matched,
        by_role,
        facets,
    })
}
