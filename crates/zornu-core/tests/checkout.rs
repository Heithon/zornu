use std::{fs, path::Path};

use serde_json::json;
use tempfile::tempdir;
use zornu_core::{
    db,
    store::{AssetStore, StoreError},
};
use zornu_types::{DriftStatus, PackageReceipt, SafeRelPath};

fn library(path: &Path) -> (AssetStore, PackageReceipt) {
    let input = path.join("input");
    fs::create_dir_all(input.join("files")).unwrap();
    fs::create_dir(input.join("previews")).unwrap();
    fs::write(input.join("AGENT_GUIDE.md"), "使用这段配乐").unwrap();
    fs::write(input.join("files/clip"), b"original").unwrap();
    let manifest = json!({"id":"music","version":"1.0.0","name":"配乐","role":"material",
        "form":"solid","modality":"audio","category":"声音与文字","summary":"短片配乐","tags":[],
        "files":[{"path":"files/clip","blake3":blake3::hash(b"original").to_hex().as_str()}]});
    fs::write(input.join("asset.json"), manifest.to_string()).unwrap();
    let mut store = AssetStore::open_in(&path.join("library")).unwrap();
    let receipt = store.register(&input).unwrap();
    (store, receipt)
}

fn project(path: &Path, id: &str) {
    fs::create_dir(path).unwrap();
    let manifest = json!({"project_id":id,"name":"外部工程","summary":"","project_type":"video",
        "used_assets":[],"editor_setting":{"view":2},"entries":[{"kind":"command",
        "id":"preview","label":"预览","command":"example-preview","editor_flag":true}]});
    fs::write(path.join("zornu.json"), manifest.to_string()).unwrap();
}

fn manifest(project: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(project.join("zornu.json")).unwrap()).unwrap()
}

#[test]
fn stages_and_removes_pending_without_losing_project_fields() {
    let temp = tempdir().unwrap();
    let (mut store, pkg) = library(temp.path());
    let work = temp.path().join("movie");
    project(&work, "movie");
    let mut original = manifest(&work);
    let mut earlier = json!({"uid": pkg.uid, "copied_to": "old-score",
        "source_hash": pkg.content_hash, "editor_flag": true});
    original["used_assets"] = json!([earlier]);
    fs::write(work.join("zornu.json"), original.to_string()).unwrap();
    earlier["state"] = "copied".into();
    let db = db::open_in(&temp.path().join("library")).unwrap();
    store.stage_asset(&work, &pkg.uid, Some("片头")).unwrap();
    store.stage_asset(&work, &pkg.uid, None).unwrap();
    assert_eq!(
        manifest(&work)["assets"],
        json!([earlier, {"uid":"music@1.0.0","state":"pending","note":"片头"}])
    );
    assert!(!work.join("audio").exists());
    let state: String = db
        .query_row(
            "SELECT state FROM project_assets WHERE project_id='movie' AND copied_to=''",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
    assert_eq!(state, "pending");
    store.unstage_asset(&work, &pkg.uid).unwrap();
    let doc = manifest(&work);
    assert_eq!(doc["assets"], json!([earlier]));
    assert_eq!(doc["editor_setting"]["view"], 2);
    assert_eq!(doc["entries"][0]["editor_flag"], true);
    assert!(doc.get("used_assets").is_none());
    assert_eq!(
        db.query_row(
            "SELECT group_concat(state) FROM project_assets WHERE project_id='movie'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "copied"
    );
}

#[test]
fn copies_and_protects_project_edits() {
    let temp = tempdir().unwrap();
    let (mut store, pkg) = library(temp.path());
    let work = temp.path().join("movie");
    project(&work, "movie");
    let dest: SafeRelPath = "audio/theme/".parse().unwrap();
    let payload = work.join("audio/theme/files/clip");
    let db = db::open_in(&temp.path().join("library")).unwrap();
    store.stage_asset(&work, &pkg.uid, Some("片头")).unwrap();
    let source = temp.path().join("library/store/music/1.0.0/files/clip");
    let original_mode = fs::metadata(&source).unwrap().permissions();
    let mut read_only = original_mode.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&source, read_only).unwrap();
    fs::create_dir_all(work.join("audio/theme")).unwrap();
    assert_eq!(
        store
            .checkout_asset(&work, &pkg.uid, &dest, None, false)
            .unwrap(),
        pkg.content_hash
    );
    fs::set_permissions(&source, original_mode).unwrap();
    assert_eq!(fs::read(&payload).unwrap(), b"original");
    assert!(!fs::metadata(&payload).unwrap().permissions().readonly());
    let doc = manifest(&work);
    assert_eq!(doc["assets"][0]["source_hash"], pkg.content_hash);
    assert_eq!(doc["assets"][0]["note"], "片头");
    assert_eq!(doc["assets"][0]["state"], "copied");
    assert_eq!(
        store.refresh_project_assets(&work).unwrap()[0].drift_status,
        DriftStatus::Clean
    );
    fs::write(&payload, b"my edit").unwrap();
    assert!(
        matches!(store.checkout_asset(&work, &pkg.uid, &dest, None, false),
        Err(StoreError::LocalChanges(path)) if path == dest)
    );
    assert_eq!(fs::read(&payload).unwrap(), b"my edit");
    let copy = store.refresh_project_assets(&work).unwrap().remove(0);
    assert_eq!(copy.drift_status, DriftStatus::Modified);
    assert_ne!(
        copy.working_hash.as_deref(),
        Some(pkg.content_hash.as_str())
    );
    let indexed: String = db
        .query_row(
            "SELECT drift_status FROM project_assets WHERE project_id='movie'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(indexed, "modified");
    assert_eq!(fs::read(&source).unwrap(), b"original");
    // A creator packages the edited clip as a new version, then uses it in a second project.
    let edited = work.join("audio/theme");
    let mut spec: serde_json::Value =
        serde_json::from_slice(&fs::read(edited.join("asset.json")).unwrap()).unwrap();
    spec["version"] = "1.1.0".into();
    spec["files"][0]["blake3"] = blake3::hash(b"my edit").to_hex().to_string().into();
    fs::write(edited.join("asset.json"), spec.to_string()).unwrap();
    let new_version = store.register(&edited).unwrap();
    let game = temp.path().join("game");
    project(&game, "game");
    store
        .checkout_asset(&game, &new_version.uid, &dest, None, false)
        .unwrap();
    assert_eq!(
        fs::read(game.join("audio/theme/files/clip")).unwrap(),
        b"my edit"
    );
    store
        .checkout_asset(&work, &pkg.uid, &dest, None, true)
        .unwrap();
    assert_eq!(fs::read(&payload).unwrap(), b"original");
    fs::remove_dir_all(work.join("audio/theme")).unwrap();
    assert_eq!(
        store.refresh_project_assets(&work).unwrap()[0].drift_status,
        DriftStatus::Missing
    );
}

#[test]
fn checkout_rejects_foreign_directories_and_linked_parents() {
    let temp = tempdir().unwrap();
    let work = temp.path().join("game");
    project(&work, "game");
    let (mut store, pkg) = library(&work);
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::create_dir(work.join("handmade")).unwrap();
    fs::write(work.join("handmade/keep"), b"keep").unwrap();
    let link = work.join("linked");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        assert!(std::process::Command::new("powershell.exe")
            .args(["-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ZORNU_TEST_LINK -Target $env:ZORNU_TEST_TARGET | Out-Null"])
            .env("ZORNU_TEST_LINK", &link).env("ZORNU_TEST_TARGET", &outside)
            .creation_flags(0x08000000).status().unwrap().success());
    }
    for name in [
        "linked/theme",
        "handmade",
        ".zornu",
        #[cfg(windows)]
        "LIBRARY/new",
        #[cfg(not(windows))]
        "library/new",
    ] {
        assert!(
            store
                .checkout_asset(&work, &pkg.uid, &name.parse().unwrap(), None, true)
                .is_err()
        );
    }
    assert!(!outside.join("theme").exists());
    assert!(!work.join("library/new").exists());
    assert_eq!(fs::read(work.join("handmade/keep")).unwrap(), b"keep");
    assert!(manifest(&work).get("assets").is_none());
}

#[test]
fn failed_checkout_preserves_the_selection_and_can_be_retried() {
    let temp = tempdir().unwrap();
    let (mut store, pkg) = library(temp.path());
    let work = temp.path().join("movie");
    project(&work, "movie");
    let dest = "score".parse().unwrap();
    store.stage_asset(&work, &pkg.uid, None).unwrap();
    let before = fs::read(work.join("zornu.json")).unwrap();
    let conn = db::open_in(&temp.path().join("library")).unwrap();
    conn.execute_batch("CREATE TRIGGER stop_copy BEFORE INSERT ON project_assets WHEN NEW.state='copied' BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(
        store
            .checkout_asset(&work, &pkg.uid, &dest, None, false)
            .is_err()
    );
    assert_eq!(fs::read(work.join("zornu.json")).unwrap(), before);
    assert!(!work.join("score").exists());
    conn.execute_batch("DROP TRIGGER stop_copy").unwrap();
    store
        .checkout_asset(&work, &pkg.uid, &dest, None, false)
        .unwrap();
    assert_eq!(
        fs::read(work.join("score/files/clip")).unwrap(),
        b"original"
    );
}

#[test]
fn interrupted_overwrite_restores_the_uncommitted_project_edits() {
    let temp = tempdir().unwrap();
    let (mut store, pkg) = library(temp.path());
    let work = temp.path().join("movie");
    project(&work, "movie");
    let dest = "score".parse().unwrap();
    store
        .checkout_asset(&work, &pkg.uid, &dest, None, false)
        .unwrap();
    drop(store);

    // Files have been swapped but the new manifest has not been published yet.
    let stage = work.join(".zornu/checkout-interrupted");
    fs::create_dir_all(stage.join("old")).unwrap();
    fs::write(stage.join("old/project-mix"), b"keep local mix").unwrap();
    fs::write(
        stage.join("next"),
        fs::read(work.join("zornu.json")).unwrap(),
    )
    .unwrap();
    fs::write(stage.join("ready"), []).unwrap();
    let home = temp.path().join("library");
    let key = blake3::hash(
        dunce::canonicalize(&work)
            .unwrap()
            .to_str()
            .unwrap()
            .as_bytes(),
    );
    let journal = home
        .join("store")
        .join(format!(".checkout-{}", key.to_hex()));
    fs::write(
        &journal,
        json!({"stage":"checkout-interrupted","copy":[dest, pkg.content_hash]}).to_string(),
    )
    .unwrap();

    let mut reopened = AssetStore::open_in(&home).unwrap();
    fs::write(work.join("score/latest-mix"), b"after interruption").unwrap();
    assert!(reopened.refresh_project_assets(&work).is_err());
    fs::rename(work.join("score"), work.join("saved-score")).unwrap();
    let status = reopened.refresh_project_assets(&work).unwrap();
    assert_eq!(status[0].drift_status, DriftStatus::Modified);
    assert_eq!(
        fs::read(work.join("score/project-mix")).unwrap(),
        b"keep local mix"
    );
    assert_eq!(
        fs::read(work.join("saved-score/latest-mix")).unwrap(),
        b"after interruption"
    );
    assert!(!stage.exists());
    assert!(!journal.exists());
}

#[test]
fn tolerates_links_inside_working_copy_and_guards_project_identity() {
    let temp = tempdir().unwrap();
    let (mut store, pkg) = library(temp.path());
    let work = temp.path().join("movie");
    project(&work, "movie");
    let widget: SafeRelPath = "tools/widget".parse().unwrap();
    let backup: SafeRelPath = "tools/backup".parse().unwrap();
    store
        .checkout_asset(&work, &pkg.uid, &widget, None, false)
        .unwrap();
    store
        .checkout_asset(&work, &pkg.uid, &backup, None, false)
        .unwrap();

    let conn = db::open_in(&temp.path().join("library")).unwrap();
    let saved_dir: String = conn
        .query_row(
            "SELECT workspace_dir FROM projects WHERE id='movie'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        saved_dir,
        dunce::canonicalize(&work).unwrap().to_str().unwrap()
    );
    #[cfg(windows)]
    assert!(!saved_dir.starts_with(r"\\?\"));

    let outside = temp.path().join("outside_deps");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"external").unwrap();
    let shared_cache = outside.join("shared_readonly.bin");
    fs::write(&shared_cache, b"cached-pkg").unwrap();
    let original_cache_mode = fs::metadata(&shared_cache).unwrap().permissions();
    let mut cache_ro = original_cache_mode.clone();
    cache_ro.set_readonly(true);
    fs::set_permissions(&shared_cache, cache_ro).unwrap();
    fs::hard_link(&shared_cache, work.join("tools/widget/files/cached.bin")).unwrap();

    let nested_link = work.join("tools/widget/node_modules_link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &nested_link).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        assert!(std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ZORNU_TEST_LINK -Target $env:ZORNU_TEST_TARGET | Out-Null"])
            .env("ZORNU_TEST_LINK", &nested_link)
            .env("ZORNU_TEST_TARGET", &outside)
            .creation_flags(0x08000000)
            .status()
            .unwrap()
            .success());
    }
    let locked_clip = work.join("tools/widget/files/clip");
    let mut ro = fs::metadata(&locked_clip).unwrap().permissions();
    ro.set_readonly(true);
    fs::set_permissions(&locked_clip, ro).unwrap();

    let statuses = store.refresh_project_assets(&work).unwrap();
    assert_eq!(statuses.len(), 2);
    assert_eq!(statuses[0].drift_status, DriftStatus::Modified);
    assert!(statuses[0].working_hash.is_some());
    assert_eq!(statuses[1].drift_status, DriftStatus::Clean);
    assert!(matches!(
        store.checkout_asset(&work, &pkg.uid, &widget, None, false),
        Err(StoreError::LocalChanges(path)) if path == widget
    ));

    store
        .checkout_asset(&work, &pkg.uid, &widget, None, true)
        .unwrap();
    assert!(!nested_link.exists());
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"external");
    assert!(
        fs::metadata(&shared_cache)
            .unwrap()
            .permissions()
            .readonly()
    );
    fs::set_permissions(&shared_cache, original_cache_mode).unwrap();
    assert_eq!(
        store.refresh_project_assets(&work).unwrap()[0].drift_status,
        DriftStatus::Clean
    );

    conn.execute_batch(
        "UPDATE projects SET unread_checkpoint_id='film_cut' WHERE id='movie';
         INSERT INTO feedback_notes(id,project_id,checkpoint_id,item_id,seq_num,anchor_json,note,created_at)
         VALUES ('ann_1','movie','cp_01','it_1',1,'{}','keep on movie',1);",
    )
    .unwrap();
    let mut replaced = manifest(&work);
    replaced["project_id"] = "trailer".into();
    fs::write(work.join("zornu.json"), replaced.to_string()).unwrap();
    assert!(matches!(
        store.refresh_project_assets(&work),
        Err(StoreError::ProjectConflict(_))
    ));
    let (owner, unread): (String, String) = conn
        .query_row(
            "SELECT f.project_id, p.unread_checkpoint_id FROM feedback_notes f JOIN projects p ON p.id=f.project_id WHERE f.id='ann_1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(owner, "movie");
    assert_eq!(unread, "film_cut");
}
