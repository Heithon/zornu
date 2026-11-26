use std::{collections::BTreeMap, fs, io::Write, path::Path};

use tempfile::tempdir;
use zornu_core::{
    db,
    store::{AssetStore, StoreError},
};

const ABC_HASH: &str = "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85";
const TEST_CREDENTIAL: &str = "fixtureOnly4.LocalMedia7/ExampleData";

fn package(dir: &Path, id: &str) -> serde_json::Value {
    fs::create_dir_all(dir.join("files")).unwrap();
    fs::create_dir(dir.join("previews")).unwrap();
    fs::write(dir.join("AGENT_GUIDE.md"), "Use the clip.").unwrap();
    fs::write(dir.join("files/clip.bin"), b"abc").unwrap();
    let manifest = serde_json::json!({
        "id": id, "version": "1.0.0", "name": id, "role": "material",
        "form": "solid", "modality": "audio", "category": "声音与文字",
        "tags": [], "summary": "录音片段",
        "files": [{ "path": "files/clip.bin", "blake3": ABC_HASH }]
    });
    fs::write(dir.join("asset.json"), manifest.to_string()).unwrap();
    manifest
}

fn glb_with_extras(extras: &serde_json::Value) -> Vec<u8> {
    let mut json = serde_json::to_vec(&serde_json::json!({
        "asset": { "version": "2.0" },
        "extras": extras,
    }))
    .unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let chunk_len = u32::try_from(json.len()).unwrap();
    let mut glb = b"glTF\x02\0\0\0".to_vec();
    glb.extend_from_slice(&(20 + chunk_len).to_le_bytes());
    glb.extend_from_slice(&chunk_len.to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json);
    glb
}

#[test]
fn registers_a_verified_directory_and_indexes_it_once() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let source = tmp.path().join("input");
    package(&source, "clip");
    let mut store = AssetStore::open_in(&home).unwrap();
    let receipt = store.register(&source).unwrap();
    assert_eq!(receipt, store.register(&source).unwrap());
    assert_eq!(
        fs::read(home.join("store/clip/1.0.0/files/clip.bin")).unwrap(),
        b"abc"
    );
    let conn = db::open_in(&home).unwrap();
    let hits = db::search(&conn, &db::AssetQuery::default()).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "clip");
    let indexed: String = conn
        .query_row("SELECT content_hash FROM assets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(indexed, receipt.content_hash);
    fs::write(source.join("AGENT_GUIDE.md"), "Updated guide").unwrap();
    assert!(matches!(
        store.register(&source),
        Err(StoreError::ContentConflict(_))
    ));
    assert_eq!(
        fs::read(home.join("store/clip/1.0.0/AGENT_GUIDE.md")).unwrap(),
        b"Use the clip."
    );
}

#[test]
fn store_rejects_bad_paths_hashes_and_embedded_credentials_before_publication() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let source = tmp.path().join("input");
    let mut manifest = package(&source, "clip");
    let mut store = AssetStore::open_in(&home).unwrap();
    fs::write(source.join("files/clip.bin"), b"changed").unwrap();
    assert!(matches!(
        store.register(&source),
        Err(StoreError::FileHash(_))
    ));
    manifest["files"][0]["path"] = "../outside".into();
    fs::write(source.join("asset.json"), manifest.to_string()).unwrap();
    assert!(matches!(
        store.register(&source),
        Err(StoreError::Json { .. })
    ));
    manifest["files"][0]["path"] = "files/clip.bin".into();
    fs::write(source.join("asset.json"), manifest.to_string()).unwrap();
    fs::write(source.join("files/clip.bin"), b"abc").unwrap();

    // Standing in for a hard-coded credential split between two stream reads.
    let text = format!(
        "{}\nservice_token = {TEST_CREDENTIAL}",
        " ".repeat(65 * 1024 - 22)
    );
    fs::write(source.join("AGENT_GUIDE.md"), text).unwrap();
    let err = store.register(&source).unwrap_err();
    assert!(matches!(err, StoreError::Secret));
    assert!(!format!("{err:?}").contains(TEST_CREDENTIAL));
    assert!(!home.join("store/clip").exists());
    assert!(!home.join("store/.staging").exists());
    assert!(
        db::search(&db::open_in(&home).unwrap(), &Default::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn store_rejects_credentials_in_media_metadata() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("input");
    package(&source, "rig");
    let preview = glb_with_extras(&serde_json::json!({ "service_token": TEST_CREDENTIAL }));
    fs::write(source.join("previews/rig.glb"), preview).unwrap();

    let mut store = AssetStore::open_in(&tmp.path().join("library")).unwrap();
    assert!(matches!(store.register(&source), Err(StoreError::Secret)));
}

#[test]
fn transfers_transitive_dependencies_and_reports_destination_requirements() {
    let tmp = tempdir().unwrap();
    let first = tmp.path().join("first");
    let second = tmp.path().join("second");
    let mut source = AssetStore::open_in(&first).unwrap();
    for id in ["root", "middle", "leaf"] {
        let dir = tmp.path().join(id);
        let mut m = package(&dir, id);
        match id {
            "root" => {
                m["parent_uid"] = "missing-parent@1.0.0".into();
                m["requirements"] =
                    serde_json::json!({"runtimes":["Node>=20","uv==0.5.0"],"env_os":[]});
                m["auth"] = serde_json::json!({"provider":"music","env_map":{"API_KEY":"ZORNU_CRED_API_KEY"}});
                fs::write(
                    dir.join("dependencies.lock"),
                    r#"{"assets":["middle@1.0.0"],"runtimes":["ffmpeg>=6.0"]}"#,
                )
                .unwrap();
            }
            "middle" => m["parent_uid"] = "leaf@1.0.0".into(),
            "leaf" => m["parent_uid"] = "root@1.0.0".into(),
            _ => unreachable!(),
        }
        fs::write(dir.join("asset.json"), m.to_string()).unwrap();
        source.register(&dir).unwrap();
    }
    let zip = tmp.path().join("transfer.zornu.zip");
    let bundle = source
        .export_archive(&"root@1.0.0".parse().unwrap(), &zip)
        .unwrap();
    assert_eq!(bundle.packages.len(), 3);
    let mut target = AssetStore::open_in(&second).unwrap();
    let conn = db::open_in(&second).unwrap();
    let installed = BTreeMap::from([
        ("node".into(), semver::Version::new(22, 0, 0)),
        ("uv".into(), semver::Version::new(0, 5, 0)),
        ("ffmpeg".into(), semver::Version::new(5, 1, 0)),
    ]);
    conn.execute_batch(
        "CREATE TRIGGER stop_import BEFORE INSERT ON assets WHEN NEW.id='middle'
        BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
    )
    .unwrap();
    assert!(target.import_archive(&zip, &installed).is_err());
    assert!(db::search(&conn, &Default::default()).unwrap().is_empty());
    assert!(!second.join("store/root/1.0.0").exists());
    conn.execute_batch("DROP TRIGGER stop_import").unwrap();
    let report = target.import_archive(&zip, &installed).unwrap();
    assert_eq!(report.bundle.packages, bundle.packages);
    assert_eq!(
        report.missing_assets,
        ["missing-parent@1.0.0".parse().unwrap()]
    );
    assert_eq!(report.missing_runtimes, ["ffmpeg>=6.0"]);
    assert_eq!(report.missing_providers, ["music"]);
    for p in report.bundle.packages {
        let (id, version) = p.uid.parts();
        let folder = second.join("store").join(id).join(version);
        assert_eq!(target.register(&folder).unwrap(), p);
        assert_eq!(fs::read(folder.join("files/clip.bin")).unwrap(), b"abc");
    }
    conn.execute_batch(
        "INSERT INTO credential_providers(provider,display_name,fields_schema,status)
                        VALUES ('music','Music','{}','configured')",
    )
    .unwrap();
    assert!(
        target
            .import_archive(&zip, &installed)
            .unwrap()
            .missing_providers
            .is_empty()
    );
    fs::write(first.join("store/leaf/1.0.0/AGENT_GUIDE.md"), "modified").unwrap();
    let broken = tmp.path().join("broken.zornu.zip");
    assert!(matches!(
        source.export_archive(&bundle.root, &broken),
        Err(StoreError::ContentConflict(_))
    ));
    assert!(!broken.exists());
}

#[test]
fn import_reports_a_dependency_with_different_uid_casing_as_missing() {
    let tmp = tempdir().unwrap();
    let clip = tmp.path().join("clip-input");
    package(&clip, "Clip");
    let scene = tmp.path().join("scene-input");
    let mut manifest = package(&scene, "scene");
    manifest["parent_uid"] = "clip@1.0.0".into();
    fs::write(scene.join("asset.json"), manifest.to_string()).unwrap();

    let mut source = AssetStore::open_in(&tmp.path().join("source")).unwrap();
    source.register(&clip).unwrap();
    let root = source.register(&scene).unwrap();
    let archive = tmp.path().join("scene.zornu.zip");
    let bundle = source.export_archive(&root.uid, &archive).unwrap();
    assert_eq!(bundle.packages, [root]);

    let home = tmp.path().join("target");
    let mut target = AssetStore::open_in(&home).unwrap();
    target.register(&clip).unwrap();
    // Make the referenced spelling exist on disk on both case-sensitive and insensitive volumes.
    fs::create_dir_all(home.join("store/clip/1.0.0")).unwrap();
    let report = target.import_archive(&archive, &BTreeMap::new()).unwrap();
    assert_eq!(report.missing_assets, ["clip@1.0.0".parse().unwrap()]);
}

#[test]
fn store_rejects_an_archive_member_outside_its_package() {
    let tmp = tempdir().unwrap();
    let input = tmp.path().join("input");
    package(&input, "clip");
    let mut source = AssetStore::open_in(&tmp.path().join("first")).unwrap();
    let receipt = source.register(&input).unwrap();
    let archive = tmp.path().join("clip.zornu.zip");
    source.export_archive(&receipt.uid, &archive).unwrap();
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(&archive)
        .unwrap();
    let mut zip = zip::ZipWriter::new_append(file).unwrap();
    zip.start_file(
        "packages/clip/1.0.0/../unexpected",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"fixture").unwrap();
    zip.finish().unwrap();
    let home = tmp.path().join("second");
    let mut target = AssetStore::open_in(&home).unwrap();
    assert!(matches!(
        target.import_archive(&archive, &BTreeMap::new()),
        Err(StoreError::Boundary(_) | StoreError::UnsafePath)
    ));
    assert!(!home.join("store/clip").exists());
    assert!(!home.join("store/.staging").exists());
}

#[test]
fn store_rejects_a_linked_directory_in_a_package() {
    let tmp = tempdir().unwrap();
    let input = tmp.path().join("input");
    let outside = tmp.path().join("outside");
    package(&input, "clip");
    fs::create_dir(&outside).unwrap();
    let link = input.join("previews/external");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // A junction exercises Windows reparse points without requiring symlink privileges.
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ZORNU_TEST_LINK -Target $env:ZORNU_TEST_TARGET | Out-Null"])
            .env("ZORNU_TEST_LINK", &link).env("ZORNU_TEST_TARGET", &outside)
            .creation_flags(0x08000000).status().unwrap();
        assert!(status.success());
    }
    let home = tmp.path().join("library");
    let mut store = AssetStore::open_in(&home).unwrap();
    assert!(matches!(
        store.register(&input),
        Err(StoreError::UnsafePath)
    ));
    assert!(!home.join("store/clip").exists());
}

#[test]
fn reopening_recovers_interrupted_publication_using_the_database_commit() {
    let tmp = tempdir().unwrap();
    let input = tmp.path().join("input");
    let home = tmp.path().join("library");
    package(&input, "committed");
    let mut store = AssetStore::open_in(&home).unwrap();
    store.register(&input).unwrap();
    drop(store);
    let root = home.join("store");
    let stage = root.join(".staging");
    fs::create_dir(&stage).unwrap();
    fs::create_dir_all(root.join("interrupted/1.0.0")).unwrap();
    fs::write(
        stage.join("publish.json"),
        r#"[["0","COMMITTED@1.0.0"],["1","interrupted@1.0.0"]]"#,
    )
    .unwrap();
    AssetStore::open_in(&home).unwrap();
    assert!(root.join("committed/1.0.0/asset.json").is_file());
    assert!(!root.join("interrupted").exists());
    assert!(!stage.exists());
}

#[test]
fn allows_benign_3d_keys_and_rejects_unlisted_outside_files() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("library");
    let source = tmp.path().join("glb_pkg");
    let mut manifest = package(&source, "biped-rig");
    let glb = glb_with_extras(&serde_json::json!({
        "key": "Character_Biped_Walk_01", "shape_key": "Mouth_Smile_Wide_Left"
    }));
    let glb_hash = blake3::hash(&glb).to_hex().to_string();
    fs::write(source.join("files/clip.bin"), glb).unwrap();
    fs::write(
        source.join("AGENT_GUIDE.md"),
        "shape_key = \"Mouth_Smile_Wide_Left\"\nanimation_key = \"renders/cp04/playblast_v4.mp4\"\nconst apiKey = import.meta.env.VITE_PUBLIC_TOKEN_NAME;\napi_key = os.environ.ZORNU_API_KEY\ntoken = secrets.token_urlsafe(32)\n",
    )
    .unwrap();
    manifest["files"][0]["blake3"] = glb_hash.into();
    fs::write(source.join("asset.json"), manifest.to_string()).unwrap();

    let mut store = AssetStore::open_in(&home).unwrap();
    store.register(&source).unwrap();
    let upper = tmp.path().join("upper");
    package(&upper, "Biped-Rig");
    assert!(store.register(&upper).is_err());

    let dotted_secret = tmp.path().join("dotted_secret");
    package(&dotted_secret, "cfg-leak");
    fs::write(
        dotted_secret.join("AGENT_GUIDE.md"),
        "password = MySecret.Pass2026_Prod\n",
    )
    .unwrap();
    assert!(matches!(
        store.register(&dotted_secret),
        Err(StoreError::Secret)
    ));

    fs::write(source.join("stray.py"), "print('unlisted')").unwrap();
    manifest["version"] = "1.0.1".into();
    fs::write(source.join("asset.json"), manifest.to_string()).unwrap();
    assert!(matches!(
        store.register(&source),
        Err(StoreError::Layout(_))
    ));
}
