use std::{
    sync::{Barrier, mpsc},
    thread,
    time::{Duration, Instant},
};

use rusqlite::Connection;
use tempfile::tempdir;
use zornu_core::db::{
    AssetFilter, AssetQuery, DbError, MatchMode, Selection, index_asset, list_tags, open_in, search,
};
use zornu_types::{
    AssetForm, AssetManifest, AssetRole, Category, ControlledTag, Modality, TagFacet,
};

fn connector() -> AssetManifest {
    let spec = include_str!("../../../docs/zornu开发文档.md");
    let section = spec.split_once("### 4.1 ").unwrap().1;
    let example = section
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    serde_json::from_str(example).unwrap()
}

fn tags(names: &[&str]) -> Vec<ControlledTag> {
    names.iter().map(|name| name.parse().unwrap()).collect()
}

fn index_fixture(db: &mut Connection, asset: &AssetManifest, hash: &str) {
    let manifest = serde_json::to_string(asset).unwrap();
    index_asset(db, &manifest, hash).unwrap();
}

fn ids(conn: &Connection, query: &AssetQuery) -> Vec<String> {
    search(conn, query)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect()
}

#[test]
fn indexing_is_atomic_idempotent_and_survives_reopening() {
    let home = tempdir().unwrap();
    let mut db = open_in(home.path()).unwrap();
    let mut asset = connector();
    let uid = format!("{}@{}", asset.id, asset.version);
    asset.parent_uid = Some("gen-missing-parent@2.1.0".parse().unwrap());
    asset.tags = tags(&["题材:日常跑车", "题材:交通载具", "风格:颗粒胶片"]);
    let mut document = serde_json::to_value(&asset).unwrap();
    document["x-editor"] = serde_json::json!("配乐工作台");
    let manifest = serde_json::to_string_pretty(&document).unwrap();

    // Fail after the asset and vocabulary writes to exercise rollback, then retry the same import.
    db.execute_batch(
        "CREATE TEMP TRIGGER stop_index BEFORE INSERT ON asset_tags
        BEGIN SELECT RAISE(ABORT, 'index interrupted'); END;",
    )
    .unwrap();
    assert!(index_asset(&mut db, &manifest, "content-a").is_err());
    assert!(search(&db, &AssetQuery::default()).unwrap().is_empty());
    assert!(
        !list_tags(&db, Some(TagFacet::Style), false)
            .unwrap()
            .contains(&asset.tags[2])
    );
    db.execute_batch("DROP TRIGGER stop_index").unwrap();
    index_asset(&mut db, &manifest, "content-a").unwrap();
    index_asset(&mut db, &manifest.replace('\n', "\r\n"), "content-a").unwrap();
    assert!(matches!(
        index_asset(&mut db, &manifest, "different"),
        Err(DbError::VersionConflict(_))
    ));
    drop(db);

    let db = open_in(home.path()).unwrap();
    let settings: (String, i64, bool, i64) = db
        .query_row(
            "SELECT journal_mode, synchronous, foreign_keys, timeout FROM pragma_journal_mode,
         pragma_synchronous, pragma_foreign_keys, pragma_busy_timeout",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(settings, ("wal".into(), 1, true, 5000));
    let query = AssetQuery {
        text: "电子合成 日常跑车".into(),
        filters: vec![AssetFilter::Tags(Selection::Is(
            "题材:日常跑车".parse().unwrap(),
        ))],
        ..AssetQuery::default()
    };
    let rows = search(&db, &query).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].modality, Modality::Audio);
    assert_eq!(rows[0].project_count, 0);
    assert_eq!(rows[0].tags, tags(&["题材:交通载具", "风格:颗粒胶片"]));
    let saved: String = db
        .query_row(
            "SELECT manifest_json FROM assets WHERE uid = ?1",
            [uid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(saved, manifest);
}

#[test]
fn builtin_vocabulary_stays_clean_from_custom_asset_tags() {
    let home = tempdir().unwrap();
    let mut db = open_in(home.path()).unwrap();
    let mut asset = connector();
    let custom: ControlledTag = "风格:颗粒胶片".parse().unwrap();
    asset.tags = vec!["题材:日常跑车".parse().unwrap(), custom.clone()];
    index_fixture(&mut db, &asset, "hash-1");

    assert!(
        !list_tags(&db, Some(TagFacet::Style), true)
            .unwrap()
            .contains(&custom)
    );
    assert!(
        list_tags(&db, Some(TagFacet::Style), false)
            .unwrap()
            .contains(&custom)
    );
    assert_eq!(
        ids(
            &db,
            &AssetQuery {
                text: "conn-synth".into(),
                ..AssetQuery::default()
            }
        ),
        [asset.id.clone()]
    );

    db.execute("DELETE FROM assets WHERE id = ?1", [&asset.id])
        .unwrap();
    assert!(
        !list_tags(&db, Some(TagFacet::Style), false)
            .unwrap()
            .contains(&custom)
    );
    let fts_rows: i64 = db
        .query_row("SELECT count(*) FROM assets_fts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fts_rows, 0);
}

#[test]
fn combines_multi_term_keywords_facets_and_cross_project_usage() {
    use AssetFilter::{
        Category as ByCategory, Form, Modality as ByModality, ProjectUse, Role, Tags,
    };
    use Selection::{All, Any, Exclude, Is};
    let home = tempdir().unwrap();
    let mut db = open_in(home.path()).unwrap();
    let mut asset = connector();
    asset.role = AssetRole::Material;
    asset.form = AssetForm::Kit;
    asset.modality = Modality::Model3d;
    asset.category = Category::Environment;
    asset.version = "1.0.0".into();
    for (id, name, labels) in [
        (
            "a",
            "骑楼外景 100%",
            &[
                "题材:城市",
                "风格:写实",
                "氛围:雨夜",
                "特性:模块化",
                "特性:支持烘焙",
            ][..],
        ),
        (
            "b",
            "骑楼内景",
            &["题材:城市", "风格:写实", "氛围:晴朗午后"][..],
        ),
        ("c", "骑楼草图", &["题材:城市", "氛围:雨夜"][..]),
        ("d", "内景草图", &["题材:生活物品"][..]),
    ] {
        asset.id = id.into();
        asset.name = name.into();
        asset.tags = tags(labels);
        index_fixture(&mut db, &asset, id);
    }
    db.execute_batch("INSERT INTO projects(id,name,project_type,workspace_dir,manifest_json,updated_at)
        VALUES ('film','短片','video','film','{}',0), ('game','游戏','game','game','{}',0);
        INSERT INTO project_assets(project_id,asset_uid,state,copied_to,source_hash,updated_at) VALUES
        ('film','a@1.0.0','pending','',NULL,0), ('film','b@1.0.0','copied','assets/b','hash',0),
        ('game','b@1.0.0','copied','assets/b','hash',0);").unwrap();

    let mut q = AssetQuery {
        text: "骑楼 雨夜".into(),
        filters: vec![
            Role(Is(AssetRole::Material)),
            Form(Any(vec![AssetForm::Kit, AssetForm::Solid])),
            ByCategory(Is(Category::Environment)),
            ByModality(Is(Modality::Model3d)),
            Tags(Is("题材:城市".parse().unwrap())),
            Tags(Any(tags(&["风格:写实", "风格:三渲二"]))),
            Tags(Exclude(tags(&["氛围:晴朗午后"]))),
            Tags(All(tags(&["特性:模块化", "特性:支持烘焙"]))),
            ProjectUse(Is(true)),
        ],
        ..AssetQuery::default()
    };
    assert_eq!(ids(&db, &q), ["a"]);
    q.text = "骑楼".into();
    q.filters = vec![
        ProjectUse(Is(false)),
        Tags(All(tags(&["题材:城市", "风格:写实"]))),
    ];
    q.match_mode = MatchMode::Any;
    let matched = search(&db, &q).unwrap();
    let counts: Vec<(&str, u32)> = matched
        .iter()
        .map(|item| (item.id.as_str(), item.project_count))
        .collect();
    assert_eq!(counts, [("a", 1), ("b", 2), ("c", 0)]);

    q.filters = vec![ProjectUse(Is(false))];
    assert_eq!(ids(&db, &q), ["c"]);
    q.text = "%".into();
    q.filters.clear();
    assert_eq!(ids(&db, &q), ["a"]);
    q.text = "骑楼外 城市".into();
    assert_eq!(ids(&db, &q), ["a"]);
}

#[test]
fn independent_wal_connections_see_only_complete_writes() {
    let home = tempdir().unwrap();
    let gate = Barrier::new(3);
    thread::scope(|scope| {
        let mut writers = Vec::new();
        for worker in 0..2 {
            let (gate, home) = (&gate, home.path());
            let (begin, snapshot_open) = mpsc::channel();
            let writer = scope.spawn(move || {
                gate.wait();
                let mut conn = open_in(home).unwrap();
                snapshot_open.recv().unwrap();
                let mut asset = connector();
                index_fixture(&mut conn, &asset, "shared");
                for i in 0..30 {
                    asset.id = format!("concurrent-{worker}-{i}");
                    index_fixture(&mut conn, &asset, "content");
                }
            });
            writers.push((begin, writer));
        }
        gate.wait();
        let mut conn = open_in(home.path()).unwrap();
        let snapshot = conn.transaction().unwrap();
        let query = AssetQuery {
            text: "电子合成".into(),
            limit: 100,
            ..AssetQuery::default()
        };
        assert!(search(&snapshot, &query).unwrap().is_empty());
        for (begin, _) in &writers {
            begin.send(()).unwrap();
        }
        for (_, writer) in writers {
            writer.join().unwrap();
        }
        assert!(search(&snapshot, &query).unwrap().is_empty());
        snapshot.commit().unwrap();
        let rows = search(&conn, &query).unwrap();
        assert_eq!(rows.len(), 61);
        assert!(rows.iter().all(|r| r.tags.len() == 4));
    });
    let conn = open_in(home.path()).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT usage_count FROM controlled_tags WHERE tag='题材:城市'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        61
    );
}

#[test]
#[ignore = "10,000-asset release benchmark; run just bench-search"]
fn mixed_search_10000() {
    let home = tempdir().unwrap();
    let mut db = open_in(home.path()).unwrap();
    let mut asset = connector();
    for i in 0..10_000 {
        asset.id = format!("bench-{i:05}");
        asset.role = if i % 7 == 0 {
            AssetRole::Tool
        } else {
            AssetRole::Generator
        };
        asset.name = if i % 5 == 0 {
            format!("骑楼模块 {i}")
        } else {
            format!("场景部件 {i}")
        };
        asset.tags = tags(&[
            if i % 3 == 0 {
                "题材:城市"
            } else {
                "题材:自然"
            },
            if i % 4 < 2 {
                "风格:写实"
            } else {
                "风格:三渲二"
            },
        ]);
        index_fixture(&mut db, &asset, "benchmark");
    }
    db.execute(
        "INSERT INTO projects(id,name,project_type,workspace_dir,manifest_json,updated_at)
                VALUES ('bench','临时','video','bench','{}',0)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO project_assets(project_id,asset_uid,state,updated_at)
                SELECT 'bench',uid,'pending',0 FROM assets WHERE rowid % 2 = 1",
        [],
    )
    .unwrap();
    drop(db);
    let db = open_in(home.path()).unwrap();
    let mut query = AssetQuery {
        filters: vec![
            AssetFilter::Role(Selection::Is(AssetRole::Generator)),
            AssetFilter::Tags(Selection::All(tags(&["题材:城市", "风格:写实"]))),
            AssetFilter::ProjectUse(Selection::Is(true)),
        ],
        ..AssetQuery::default()
    };
    let mut slowest = Duration::ZERO;
    for (term, count) in [
        ("骑楼模", 50),
        ("骑楼 城市", 50),
        ("骑楼", 50),
        ("巷", 0),
        ("", 50),
    ] {
        query.text = term.into();
        assert_eq!(search(&db, &query).unwrap().len(), count);
        let mut times = Vec::with_capacity(100);
        for _ in 0..100 {
            let start = Instant::now();
            assert_eq!(search(&db, &query).unwrap().len(), count);
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "{term:?}: p50 {:?}, p95 {:?}, max {:?}",
            times[49], times[94], times[99]
        );
        slowest = slowest.max(times[99]);
    }
    assert!(
        slowest < Duration::from_millis(5),
        "slowest query {slowest:?}"
    );
}
