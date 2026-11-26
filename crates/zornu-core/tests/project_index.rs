use std::{
    fs,
    io::Write,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use rusqlite::params;
use serde_json::{Value, json};
use tempfile::{NamedTempFile, tempdir};
use zornu_core::{
    db::{self, AssetQuery},
    indexer::ProjectWatcher,
    store::{AssetStore, StoreError},
};
use zornu_types::{CheckpointId, DirectoryStatus, FeedbackAnchor, FeedbackStatus, ProjectEvent};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n fixture";

fn checkpoint(id: &str) -> Value {
    json!({"id":id,"title":"Stage","summary":"","created_at":"2026-01-01T00:00:00Z",
        "items":[{"id":"img","kind":"image","title":"Frame","path":"frame.png"},
            {"id":"vid","kind":"video","title":"Clip","path":"preview.mp4"},
            {"id":"aud","kind":"audio","title":"Track","path":"music.wav"},
            {"id":"mesh","kind":"3d","title":"Model","path":"car.glb"}]})
}
fn save(root: &Path, doc: &Value) {
    let mut tmp = NamedTempFile::new_in(root).unwrap();
    tmp.write_all(doc.to_string().as_bytes()).unwrap();
    tmp.persist(root.join("zornu.json")).unwrap();
}
fn fixture(root: &Path, id: &str) -> Value {
    fs::create_dir(root).unwrap();
    let doc = json!({"project_id":id,"name":id,"project_type":"video","summary":"","extension":{"custom":true},
        "entries":[{"kind":"command","id":"preview","label":"preview","command":"echo unexpected > started.txt"}],
        "checkpoints":[checkpoint("base")]});
    save(root, &doc);
    doc
}
fn event(rx: &Receiver<ProjectEvent>, id: &str, cp: &str, deadline: Instant) {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx
            .recv_timeout(remaining)
            .expect("checkpoint event within SLA")
        {
            ProjectEvent::CheckpointPushed {
                project_id,
                checkpoint_id,
                ..
            } if project_id == id && checkpoint_id.as_str() == cp => return,
            ProjectEvent::ProjectIndexError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
}
fn pin() -> FeedbackAnchor {
    serde_json::from_value(json!({"kind":"spatial2d","shape":{"tool":"pin","x":0.4,"y":0.6}}))
        .unwrap()
}

#[test]
fn registers_and_observes_two_projects_and_independent_writers() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let mut store = AssetStore::open_in(&home).unwrap();
    let movie = tmp.path().join("movie");
    let game = tmp.path().join("game");
    let mut doc = fixture(&movie, "movie");
    fixture(&game, "game");
    store.index_project(&movie, None, None).unwrap();
    store.index_project(&game, None, None).unwrap();
    let (tx, rx) = mpsc::channel();
    let _watch = ProjectWatcher::start(&home, move |ev| tx.send(ev).unwrap()).unwrap();
    doc["checkpoints"]
        .as_array_mut()
        .unwrap()
        .insert(0, checkpoint("external"));
    let start = Instant::now();
    save(&movie, &doc);
    event(&rx, "movie", "external", start + Duration::from_millis(300));
    println!(
        "external change to committed checkpoint event: {:?}",
        start.elapsed()
    );
    assert_eq!(
        store
            .project_by_id("movie")
            .unwrap()
            .unread_checkpoint_id
            .unwrap()
            .as_str(),
        "external"
    );
    let mut independent = AssetStore::open_in(&home).unwrap();
    let cp = independent
        .push_checkpoint(&game, "new", "delta", vec![], None)
        .unwrap();
    event(
        &rx,
        "game",
        cp.id.as_str(),
        Instant::now() + Duration::from_millis(300),
    );
    store
        .mark_project_read("game", &"base".parse().unwrap())
        .unwrap();
    assert_eq!(
        store
            .project_by_dir(&game)
            .unwrap()
            .unread_checkpoint_id
            .as_ref(),
        Some(&cp.id)
    );
    store.mark_project_read("game", &cp.id).unwrap();
    assert!(
        store
            .project_by_dir(&game)
            .unwrap()
            .unread_checkpoint_id
            .is_none()
    );
    assert!(store.list_projects().unwrap().len() == 2);
    let disk: Value = serde_json::from_slice(&fs::read(game.join("zornu.json")).unwrap()).unwrap();
    assert_eq!(disk["extension"]["custom"], true);
    assert!(!movie.join("started.txt").exists() && !game.join("started.txt").exists());
    // A malformed external edit keeps the last valid snapshot.
    fs::write(game.join("zornu.json"), "{invalid").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !matches!(rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap(),
        ProjectEvent::ProjectIndexError{project_id:Some(id),..} if id=="game")
    {}
    assert_eq!(
        store.project_by_id("game").unwrap().manifest.checkpoints[0].id,
        cp.id
    );
    fs::remove_file(game.join("zornu.json")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while store.project_by_id("game").unwrap().dir_status != DirectoryStatus::Missing {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    }
    save(&game, &disk);
    let deadline = Instant::now() + Duration::from_secs(3);
    while store.project_by_id("game").unwrap().dir_status != DirectoryStatus::Online {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    }
    let fresh = tmp.path().join("new");
    fs::create_dir(&fresh).unwrap();
    let generated = store.index_project(&fresh, Some("新工程"), None).unwrap();
    assert_eq!(generated.manifest.name, "新工程");
    assert_eq!(
        generated.manifest.project_id,
        store
            .index_project(&fresh, None, None)
            .unwrap()
            .manifest
            .project_id
    );
}

#[test]
fn feedback_roundtrip_rollback_and_scoped_resolution() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let project = tmp.path().join("film");
    let mut spec = fixture(&project, "film");
    spec["checkpoints"]
        .as_array_mut()
        .unwrap()
        .push(checkpoint("old"));
    save(&project, &spec);
    let mut store = AssetStore::open_in(&home).unwrap();
    store.index_project(&project, None, None).unwrap();
    let cp: CheckpointId = "base".parse().unwrap();
    let old = "old".parse().unwrap();
    let variants = [
        ("img", serde_json::to_value(pin()).unwrap()),
        (
            "vid",
            json!({"kind":"spatial2d","video_frame":{"frame":192,"time_sec":6.4},"shape":{"tool":"rect","x":0.2,"y":0.2,"w":0.1,"h":0.2}}),
        ),
        (
            "vid",
            json!({"kind":"video_range","start_sec":1,"end_sec":2,"start_frame":24,"end_frame":48}),
        ),
        (
            "aud",
            json!({"kind":"audio_range","start_sec":4.2,"end_sec":7.1}),
        ),
        (
            "mesh",
            json!({"kind":"surface3d","mesh_name":"wheel","local_xyz":[1,2,3],"world_xyz":[4,5,6],"normal":[0,1,0],"camera_orbit":[30,15]}),
        ),
    ];
    for (i, (item, value)) in variants.into_iter().enumerate() {
        let anchor: FeedbackAnchor = serde_json::from_value(value).unwrap();
        let pair = (i < 2).then_some((PNG, PNG));
        let created = store
            .add_feedback("film", &cp, item, &anchor, "review", pair)
            .unwrap();
        assert_eq!(created.anchor, anchor);
        assert_eq!(created.seq_num as usize, i + 1);
        if pair.is_some() {
            assert_eq!(fs::read(created.raw_snapshot_path.unwrap()).unwrap(), PNG);
            assert_eq!(
                fs::read(created.marked_snapshot_path.unwrap()).unwrap(),
                PNG
            );
        } else {
            assert!(created.raw_snapshot_rel.is_none() && created.marked_snapshot_rel.is_none());
        }
    }
    store
        .add_feedback("film", &old, "img", &pin(), "keep", None)
        .unwrap();
    assert!(matches!(
        store.add_feedback(
            "film",
            &cp,
            "img",
            &pin(),
            "invalid",
            Some((b"not-png", PNG))
        ),
        Err(StoreError::InvalidFeedback(_))
    ));
    assert!(matches!(
        store.add_feedback("film", &cp, "unknown", &pin(), "missing", None),
        Err(StoreError::UnknownDeliverable)
    ));
    assert!("../base".parse::<CheckpointId>().is_err());
    let db = db::open_in(&home).unwrap();
    db.execute_batch("CREATE TRIGGER fail_feedback BEFORE INSERT ON feedback_notes BEGIN SELECT RAISE(ABORT,'synthetic failure'); END").unwrap();
    assert!(
        store
            .add_feedback("film", &cp, "img", &pin(), "retry", Some((PNG, PNG)))
            .is_err()
    );
    let dir = project.join(".zornu/feedback/base");
    assert!(!dir.join("ann_6_raw.png").exists() && !dir.join("ann_6_marked.png").exists());
    db.execute_batch("DROP TRIGGER fail_feedback").unwrap();
    // Model a stopped process after the first image rename and the second temporary write.
    let hash = blake3::hash(PNG).to_hex().to_string();
    db.execute(
        "INSERT INTO feedback_writes VALUES('film','base',6,'ann_interrupted',?1,?1)",
        params![hash],
    )
    .unwrap();
    fs::write(dir.join("ann_6_raw.png"), PNG).unwrap();
    fs::write(dir.join(".ann_interrupted_marked.tmp"), b"partial").unwrap();
    let notes = store.pull_feedback("film", Some(&cp), true).unwrap();
    assert_eq!(notes.len(), 5);
    assert!(notes.iter().all(|n| n.status == FeedbackStatus::Resolved));
    assert_eq!(
        store.pull_feedback("film", Some(&old), false).unwrap()[0].status,
        FeedbackStatus::Open
    );
    drop(store);
    let mut reopened = AssetStore::open_in(&home).unwrap();
    reopened.index_project(&project, None, None).unwrap();
    assert!(
        !dir.join("ann_6_raw.png").exists() && !dir.join(".ann_interrupted_marked.tmp").exists()
    );
    assert_eq!(
        reopened
            .add_feedback("film", &cp, "img", &pin(), "retry", Some((PNG, PNG)))
            .unwrap()
            .seq_num,
        6
    );
}

#[test]
fn parallel_feedback_allocates_distinct_numbers() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let film = tmp.path().join("film");
    fixture(&film, "film");
    let mut store = AssetStore::open_in(&home).unwrap();
    store.index_project(&film, None, None).unwrap();
    thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                let mut writer = AssetStore::open_in(&home).unwrap();
                writer
                    .add_feedback(
                        "film",
                        &"base".parse().unwrap(),
                        "img",
                        &pin(),
                        "note",
                        Some((PNG, PNG)),
                    )
                    .unwrap();
            });
        }
    });
    let seq: Vec<_> = store
        .pull_feedback("film", None, false)
        .unwrap()
        .into_iter()
        .map(|n| n.seq_num)
        .collect();
    assert_eq!(seq, (1..=8).collect::<Vec<_>>());
}

#[test]
#[ignore = "30-second mixed watcher, PNG and FTS stress gate; run with --ignored"]
fn three_project_wal_torture() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let mut store = AssetStore::open_in(&home).unwrap();
    let projects: Vec<_> = (0..3)
        .map(|i| {
            let id = format!("proj{i}");
            let root = tmp.path().join(&id);
            let mut doc = fixture(&root, &id);
            doc["checkpoints"]
                .as_array_mut()
                .unwrap()
                .insert(0, checkpoint("cp_00000000"));
            save(&root, &doc);
            store.index_project(&root, None, None).unwrap();
            (id, root, doc)
        })
        .collect();
    let mut conn = db::open_in(&home).unwrap();
    let asset = include_str!("../../../docs/zornu开发文档.md")
        .split_once("### 4.1 ")
        .unwrap()
        .1
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    db::index_asset(&mut conn, asset, "stress").unwrap();
    let (send, receive) = mpsc::channel();
    let watcher = ProjectWatcher::start(&home, move |ev| send.send(ev).unwrap()).unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    let (edits, notes, queries) = thread::scope(|scope| {
        let editing = scope.spawn(|| {
            let mut pass = 0;
            while Instant::now() < until {
                pass += 1;
                for (_, root, base) in &projects {
                    let mut next = base.clone();
                    next["checkpoints"][0]["id"] = json!(format!("cp_{pass:08}"));
                    // In-place saves exercise the other common editor path. Fixed-width
                    // snapshots avoid a truncate window while clients annotate the same item.
                    fs::OpenOptions::new()
                        .write(true)
                        .open(root.join("zornu.json"))
                        .unwrap()
                        .write_all(next.to_string().as_bytes())
                        .unwrap();
                }
                thread::sleep(Duration::from_millis(40));
            }
            pass
        });
        let annotating = scope.spawn(|| {
            let mut writer = AssetStore::open_in(&home).unwrap();
            let cp = "base".parse().unwrap();
            let anchor = pin();
            let mut pass = 0;
            while Instant::now() < until {
                for (id, _, _) in &projects {
                    writer
                        .add_feedback(id, &cp, "img", &anchor, "review", Some((PNG, PNG)))
                        .unwrap();
                }
                pass += 1;
                thread::sleep(Duration::from_millis(40));
            }
            pass
        });
        let searching = scope.spawn(|| {
            let read = db::open_in(&home).unwrap();
            let query = AssetQuery {
                text: "电子合成".into(),
                ..Default::default()
            };
            let mut count = 0;
            while Instant::now() < until {
                assert_eq!(db::search(&read, &query).unwrap().len(), 1);
                count += 1;
                thread::sleep(Duration::from_millis(4));
            }
            count
        });
        (
            editing.join().unwrap(),
            annotating.join().unwrap(),
            searching.join().unwrap(),
        )
    });
    let end = Instant::now() + Duration::from_secs(3);
    for (id, _, _) in &projects {
        while store.project_by_id(id).unwrap().manifest.checkpoints[0]
            .id
            .as_str()
            != format!("cp_{edits:08}")
        {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(store.pull_feedback(id, None, false).unwrap().len(), notes);
    }
    drop(watcher);
    for event in receive.try_iter() {
        if let ProjectEvent::ProjectIndexError { message, .. } = event {
            assert!(
                !message.to_lowercase().contains("locked")
                    && !message.to_lowercase().contains("busy"),
                "{message}"
            );
        }
    }
    println!(
        "30s: {} manifest replacements, {} PNG pairs, {queries} FTS queries",
        edits * 3,
        notes * 3
    );
}
