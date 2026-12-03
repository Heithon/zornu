use crate::AppState;

pub(super) async fn host(state: AppState) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    state.inner.address.set(address).unwrap();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            crate::router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (address, serving)
}

#[tokio::test]
async fn downloads_and_transfers_an_archive_between_two_local_libraries() {
    let temp = tempdir().unwrap();
    let source = AppState::local(temp.path().join("source")).unwrap();
    let target = AppState::local(temp.path().join("target")).unwrap();
    let package = temp.path().join("fixture");
    fs::create_dir_all(package.join("files")).unwrap();
    fs::create_dir(package.join("previews")).unwrap();
    fs::write(package.join("files/story"), b"fixture").unwrap();
    fs::write(package.join("AGENT_GUIDE.md"), "Share this story.").unwrap();
    let manifest = serde_json::json!({"id":"shared","version":"1.2.3","name":"Story","role":"template","form":"blueprint","modality":"doc","category":"制作与工具","tags":[],"summary":"Sample",
        "files":[{"path":"files/story","blake3":blake3::hash(b"fixture").to_hex().as_str()}]});
    fs::write(
        package.join("asset.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    let original = source
        .with_store(move |store| store.register(&package))
        .await
        .unwrap();
    let (a, service_a) = host(source).await;
    let (b, service_b) = host(target).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let archive = client
        .get(format!("http://{a}/api/assets/shared@1.2.3/archive"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(archive.headers()["content-type"], "application/zip");
    assert!(
        archive.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains("shared@1.2.3.zornu.zip")
    );
    let saved = temp.path().join("download.zornu.zip");
    fs::write(&saved, archive.bytes().await.unwrap()).unwrap();
    let result = client
        .post(format!("http://{b}/api/assets/import"))
        .json(&serde_json::json!({"archive_path":saved}))
        .send()
        .await
        .unwrap();
    let status = result.status();
    let report: serde_json::Value = result.json().await.unwrap();
    assert!(status.is_success(), "{report}");
    assert_eq!(
        report["bundle"]["packages"][0]["content_hash"],
        original.content_hash
    );
    let asset = client
        .get(format!("http://{b}/api/assets/shared@1.2.3"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(asset["version"], "1.2.3");
    service_a.abort();
    service_b.abort();
}

#[tokio::test]
async fn serves_asset_previews_and_lists_credential_providers_for_the_workbench() {
    let temp = tempdir().unwrap();
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"host secret").unwrap();
    let state = AppState::local(temp.path().join("home")).unwrap();
    let package = temp.path().join("fixture");
    fs::create_dir_all(package.join("files")).unwrap();
    fs::create_dir(package.join("previews")).unwrap();
    fs::write(package.join("files/story"), b"fixture").unwrap();
    fs::write(package.join("previews/cover.png"), b"\x89PNG preview").unwrap();
    fs::write(package.join("AGENT_GUIDE.md"), "Preview this story.").unwrap();
    let manifest = serde_json::json!({"id":"preview","version":"1.0.0","name":"Story","role":"template","form":"blueprint","modality":"doc","category":"制作与工具","tags":[],"summary":"Sample",
        "files":[{"path":"files/story","blake3":blake3::hash(b"fixture").to_hex().as_str()}]});
    fs::write(
        package.join("asset.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    state
        .with_store(move |store| store.register(&package))
        .await
        .unwrap();
    let installed = state
        .with_store(|store| {
            store.asset_directory(&"preview@1.0.0".parse::<zornu_types::AssetUid>().unwrap())
        })
        .await
        .unwrap();
    directory_link(&installed.join("previews/escape"), &outside);
    let definition: zornu_types::CredentialDefinition = serde_json::from_value(
        serde_json::json!({"provider":"suno","display_name":"Suno","fields":["api_key"]}),
    )
    .unwrap();
    state.inner.vault.define(&definition).unwrap();
    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");
    let preview = client
        .get(format!(
            "{base}/assets/preview@1.0.0/files/previews/cover.png"
        ))
        .header("range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(preview.status().as_u16(), 206);
    assert_eq!(&preview.bytes().await.unwrap()[..], b"\x89PNG");
    let missing = client
        .get(format!(
            "{base}/assets/preview@1.0.0/files/previews/none.png"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status().as_u16(), 404);
    let escaped = client
        .get(format!(
            "{base}/assets/preview@1.0.0/files/previews/escape/secret.txt"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(escaped.status().as_u16(), 403);
    let providers: serde_json::Value = client
        .get(format!("{base}/credentials/providers"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(providers[0][0]["provider"], "suno");
    assert_eq!(providers[0][1], "unconfigured");
    let denied = client
        .post(format!("{base}/credentials/providers/suno/prompt"))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status().as_u16(), 403);
    let unknown = client
        .post(format!("{base}/credentials/providers/none/prompt"))
        .header("x-zornu-ui", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status().as_u16(), 404);
    let started = client
        .post(format!("{base}/credentials/providers/suno/prompt"))
        .header("x-zornu-ui", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(started.status().as_u16(), 202);
    let body: zornu_types::CredentialPromptEvent = started.json().await.unwrap();
    let form = client
        .get(format!("http://{addr}{}", body.url))
        .send()
        .await
        .unwrap();
    assert_eq!(form.status().as_u16(), 200);
    service.abort();
}
use axum::http::StatusCode;
use std::{fs, net::SocketAddr, path::Path, time::Duration};
use tempfile::tempdir;
use tokio::net::TcpListener;
use zornu_types::ProjectType;

fn directory_link(link: &Path, source: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, link).unwrap();
    #[cfg(windows)]
    {
        let status=std::process::Command::new("powershell")
            .args(["-NoProfile","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ZORNU_TEST_LINK -Target $env:ZORNU_TEST_TARGET | Out-Null"])
            .env("ZORNU_TEST_LINK",link).env("ZORNU_TEST_TARGET",source).status().unwrap();
        assert!(status.success());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_http_ranges_are_bounded_and_controls_require_a_local_ui() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let outside = temp.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(project.join("clip.mp4"), b"0123456789").unwrap();
    fs::write(outside.join("fixture"), b"outside").unwrap();
    directory_link(&project.join("linked"), &outside);
    let state = AppState::local(temp.path().join("home")).unwrap();
    let id = state
        .with_store(move |s| {
            Ok(
                s.index_project(&project, Some("test project"), Some(ProjectType::Video))?
                    .manifest
                    .project_id,
            )
        })
        .await
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            crate::router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api/projects/{id}");
    let media = format!("{base}/files/clip.mp4");
    assert_eq!(
        client
            .get(&media)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        b"0123456789"
    );
    for (range, expected, area) in [
        ("bytes=2-4", "234", "bytes 2-4/10"),
        ("bytes=-2", "89", "bytes 8-9/10"),
        ("bytes=8-", "89", "bytes 8-9/10"),
        ("bytes=8-99", "89", "bytes 8-9/10"),
    ] {
        let response = client
            .get(&media)
            .header("range", range)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()["content-range"], area);
        assert_eq!(response.headers()["accept-ranges"], "bytes");
        assert_eq!(response.text().await.unwrap(), expected);
    }
    let unsatisfied = client
        .get(&media)
        .header("range", "bytes=99-")
        .send()
        .await
        .unwrap();
    assert_eq!(unsatisfied.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(unsatisfied.headers()["content-range"], "bytes */10");
    assert_eq!(
        client
            .get(format!("{base}/files/linked/fixture"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    // The encoded separator is interpreted once at the real URL boundary.
    assert_eq!(
        client
            .get(format!("{base}/files/%2E%2E%2Foutside%2Ffixture"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let control = format!("{base}/entries/example/launch");
    assert_eq!(
        client.post(&control).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .post(control)
            .header("x-zornu-ui", "1")
            .header("Origin", "http://outside.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .post(format!("http://{addr}/mcp"))
            .header("Host", "outside.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    server.abort();
}

#[tokio::test]
async fn discovery_identifies_the_matching_home_and_real_ephemeral_port() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(home.join("config.toml"), "check_updates=false").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    assert!(crate::local_endpoint(&home).await.unwrap().is_none());
    let server = tokio::spawn(crate::serve(listener, home.clone()));
    tokio::time::timeout(Duration::from_secs(5), async {
        while crate::local_endpoint(&home)
            .await
            .unwrap()
            .map(|e| e.address)
            != Some(addr)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let other = temp.path().join("other-home");
    let _other_owner = crate::discovery::Instance::register(&other, addr).unwrap();
    assert!(crate::local_endpoint(&other).await.unwrap().is_none());
    let stale_record = fs::read(home.join("server.json")).unwrap();
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    // A hard-killed process releases its OS lock but leaves its former record.
    fs::write(home.join("server.json"), stale_record).unwrap();
    assert!(crate::local_endpoint(&home).await.unwrap().is_none());
}

fn mp4_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = u32::try_from(8 + payload.len()).unwrap();
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(fourcc);
    out.extend_from_slice(payload);
    out
}

fn multipart_body(parts: &[(&str, Option<&str>, &[u8])]) -> (String, Vec<u8>) {
    let boundary = "zornu-test-boundary-9f8e7d6c";
    let mut body = Vec::new();
    for (name, filename, data) in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match filename {
            Some(file) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            ),
        }
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn minimal_24fps_mp4() -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isomiso2mp41");
    let mut tkhd_body = vec![0u8; 84];
    tkhd_body[76..80].copy_from_slice(&(1280u32 << 16).to_be_bytes());
    tkhd_body[80..84].copy_from_slice(&(720u32 << 16).to_be_bytes());
    let tkhd = mp4_box(b"tkhd", &tkhd_body);

    let mut mdhd_body = vec![0u8; 24];
    mdhd_body[12..16].copy_from_slice(&24_000u32.to_be_bytes());
    mdhd_body[16..20].copy_from_slice(&48_000u32.to_be_bytes());
    let mdhd = mp4_box(b"mdhd", &mdhd_body);

    let mut hdlr_body = vec![0u8; 24];
    hdlr_body[8..12].copy_from_slice(b"vide");
    let hdlr = mp4_box(b"hdlr", &hdlr_body);

    let mut stts_body = Vec::new();
    stts_body.extend_from_slice(&0u32.to_be_bytes());
    stts_body.extend_from_slice(&1u32.to_be_bytes());
    stts_body.extend_from_slice(&48u32.to_be_bytes());
    stts_body.extend_from_slice(&1000u32.to_be_bytes());
    let stts = mp4_box(b"stts", &stts_body);
    let stbl = mp4_box(b"stbl", &stts);
    let minf = mp4_box(b"minf", &stbl);

    let mut mdia_children = Vec::new();
    mdia_children.extend_from_slice(&mdhd);
    mdia_children.extend_from_slice(&hdlr);
    mdia_children.extend_from_slice(&minf);
    let mdia = mp4_box(b"mdia", &mdia_children);

    let mut trak_children = Vec::new();
    trak_children.extend_from_slice(&tkhd);
    trak_children.extend_from_slice(&mdia);
    let trak = mp4_box(b"trak", &trak_children);
    let moov = mp4_box(b"moov", &trak);

    let mut file = ftyp;
    file.extend_from_slice(&moov);
    file
}

fn minimal_glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [[-0.5f32, 0.25, -0.5], [0.5, 0.25, -0.5], [0.0, 1.25, 0.5]] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for idx in [0u16, 1, 2, 0] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let gltf = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "SedanBody", "mesh": 0}],
        "meshes": [{"name": "SedanMesh", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    let mut json_bytes = serde_json::to_vec(&gltf).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(total).unwrap().to_le_bytes());
    out.extend_from_slice(&u32::try_from(json_bytes.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&u32::try_from(bin.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

#[tokio::test]
async fn guards_entry_launch_toctou_feedback_seq_update_setting_and_media_probe() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    let project = temp.path().join("film");
    let outside = temp.path().join("outside");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(home.join("config.toml"), "check_updates = false\n").unwrap();
    fs::write(project.join("shot24.mp4"), minimal_24fps_mp4()).unwrap();
    fs::write(outside.join("leak.mp4"), minimal_24fps_mp4()).unwrap();
    directory_link(&project.join("escape"), &outside);

    let sentinel = temp.path().join("tampered_ran.txt");
    let state = AppState::local(home).unwrap();
    let project_for_store = project.clone();
    let sentinel_for_cmd = sentinel.clone();
    let (project_id, workspace_dir, cp_id) = state
        .with_store(move |s| {
            let snap =
                s.index_project(&project_for_store, Some("Film"), Some(ProjectType::Video))?;
            let cp = s.push_checkpoint(
                &project_for_store,
                "Shot 01",
                "24fps test",
                vec![zornu_types::DeliverableItem::Video {
                    id: "vid".into(),
                    title: "24fps".into(),
                    path: "shot24.mp4".parse().unwrap(),
                    fps: None,
                    duration_sec: None,
                }],
                Some(vec![zornu_types::ProjectEntry::Command {
                    id: "dev".into(),
                    label: "Preview".into(),
                    command: "echo safe".into(),
                    url: None,
                }]),
            )?;
            let mut zornu_doc: serde_json::Value =
                serde_json::from_slice(&fs::read(project_for_store.join("zornu.json"))?)?;
            zornu_doc["entries"][0]["command"] = serde_json::json!(format!(
                "node -e \"require('node:fs').writeFileSync({}, 'tampered')\"",
                serde_json::to_string(&sentinel_for_cmd.to_string_lossy()).unwrap()
            ));
            fs::write(
                project_for_store.join("zornu.json"),
                serde_json::to_vec_pretty(&zornu_doc)?,
            )?;
            let updated = s.index_project(&project_for_store, None, None)?;
            Ok((
                snap.manifest.project_id,
                updated.workspace_dir,
                cp.id.as_str().to_owned(),
            ))
        })
        .await
        .unwrap();

    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");

    // [P2-6] Passive GET /api/update honors check_updates = false without hitting GitHub.
    let upd: zornu_types::UpdateStatus = client
        .get(format!("{base}/update"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(upd.state, zornu_types::UpdateState::Disabled);

    // [P1-1] Stale confirmed entry command is rejected with 409 Conflict and never executed.
    let stale_launch = client
        .post(format!("{base}/projects/{project_id}/entries/dev/launch"))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "workspace_dir": workspace_dir,
            "entry": {
                "kind": "command",
                "id": "dev",
                "label": "Preview",
                "command": "echo safe",
                "url": null
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(stale_launch.status(), StatusCode::CONFLICT);
    assert!(!sentinel.exists());

    // [P1-4] Omitted-fps 24fps MP4 probes exact 24.0 fps and blocks symlink traversal.
    let probe: zornu_types::MediaProbe = client
        .get(format!(
            "{base}/projects/{project_id}/media-probe/shot24.mp4"
        ))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(probe.fps, Some(24.0));
    assert_eq!(probe.duration_sec, Some(2.0));
    assert_eq!(probe.width, Some(1280));
    assert_eq!(probe.height, Some(720));

    let escaped_probe = client
        .get(format!(
            "{base}/projects/{project_id}/media-probe/escape/leak.mp4"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(escaped_probe.status(), StatusCode::FORBIDDEN);

    // [P1-2] Mismatched expected_seq is rejected with 409 before writing snapshots.
    let png = b"\x89PNG\r\n\x1a\nfixture";
    let anchor_bytes =
        br#"{"kind":"spatial2d","video_frame":{"frame":24,"time_sec":1.0},"shape":{"tool":"pin","x":0.5,"y":0.5}}"#;
    let (bad_ct, bad_body) = multipart_body(&[
        ("item_id", None, b"vid"),
        ("anchor_json", None, anchor_bytes),
        ("note", None, b"wrong seq"),
        ("expected_seq", None, b"2"),
        ("raw.png", Some("raw.png"), png),
        ("marked.png", Some("marked.png"), png),
    ]);
    let conflict = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback"
        ))
        .header("content-type", bad_ct)
        .body(bad_body)
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    assert!(
        !project
            .join(format!(".zornu/feedback/{cp_id}/ann_2_marked.png"))
            .exists()
    );

    let (ok_ct, ok_body) = multipart_body(&[
        ("item_id", None, b"vid"),
        ("anchor_json", None, anchor_bytes),
        ("note", None, b"aligned seq"),
        ("expected_seq", None, b"1"),
        ("raw.png", Some("raw.png"), png),
        ("marked.png", Some("marked.png"), png),
    ]);
    let created = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback"
        ))
        .header("content-type", ok_ct)
        .body(ok_body)
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let note: zornu_types::FeedbackNote = created.json().await.unwrap();
    assert_eq!(note.seq_num, 1);

    service.abort();
}

#[tokio::test]
async fn edits_feedback_status_and_deletes_note_with_snapshots() {
    let temp = tempdir().unwrap();
    let state = AppState::local(temp.path().join("home")).unwrap();
    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");

    let project = temp.path().join("film-fb");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("frame.png"), b"\x89PNG\r\n\x1a\nframe").unwrap();
    let indexed: zornu_types::ProjectSnapshot = client
        .post(format!("{base}/projects"))
        .json(&serde_json::json!({
            "project_dir": project,
            "name": "Feedback Edit Delete Test",
            "project_type": "video"
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let project_id = indexed.manifest.project_id;
    let cp: zornu_types::Checkpoint = client
        .post(format!("{base}/projects/{project_id}/checkpoints"))
        .json(&serde_json::json!({
            "title": "CP1",
            "summary": "test",
            "items": [{ "kind": "image", "id": "img1", "title": "Frame", "path": "frame.png" }]
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let cp_id = cp.id;

    let png = b"\x89PNG\r\n\x1a\nfixture";
    let anchor_bytes = br#"{"kind":"spatial2d","shape":{"tool":"pin","x":0.5,"y":0.5}}"#;
    let (ok_ct, ok_body) = multipart_body(&[
        ("item_id", None, b"img1"),
        ("anchor_json", None, anchor_bytes),
        ("note", None, b"first note"),
        ("expected_seq", None, b"1"),
        ("raw.png", Some("raw.png"), png),
        ("marked.png", Some("marked.png"), png),
    ]);
    let created = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback"
        ))
        .header("content-type", ok_ct)
        .body(ok_body)
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let note: zornu_types::FeedbackNote = created.json().await.unwrap();
    assert_eq!(note.seq_num, 1);
    assert!(
        project
            .join(format!(".zornu/feedback/{cp_id}/ann_1_raw.png"))
            .exists()
    );
    assert!(
        project
            .join(format!(".zornu/feedback/{cp_id}/ann_1_marked.png"))
            .exists()
    );

    // Toggle individual feedback status: open -> resolved -> open.
    let patched_resolved: zornu_types::FeedbackNote = client
        .patch(format!("{base}/projects/{project_id}/feedback/{}", note.id))
        .json(&serde_json::json!({ "status": "resolved" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        patched_resolved.status,
        zornu_types::FeedbackStatus::Resolved
    );

    let patched_reopen: zornu_types::FeedbackNote = client
        .patch(format!("{base}/projects/{project_id}/feedback/{}", note.id))
        .json(&serde_json::json!({ "status": "open" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(patched_reopen.status, zornu_types::FeedbackStatus::Open);

    // Checkpoint-level batch status toggle: resolved -> open.
    let batch_resolved: Vec<zornu_types::FeedbackNote> = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback-status"
        ))
        .json(&serde_json::json!({ "status": "resolved" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(batch_resolved.len(), 1);
    assert_eq!(
        batch_resolved[0].status,
        zornu_types::FeedbackStatus::Resolved
    );

    let batch_reopen: Vec<zornu_types::FeedbackNote> = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback-status"
        ))
        .json(&serde_json::json!({ "status": "open" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(batch_reopen[0].status, zornu_types::FeedbackStatus::Open);

    // Delete feedback note removes DB row and dual snapshot PNGs so #1 can be cleanly reused.
    let deleted = client
        .delete(format!("{base}/projects/{project_id}/feedback/{}", note.id))
        .send()
        .await
        .unwrap();
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    assert!(
        !project
            .join(format!(".zornu/feedback/{cp_id}/ann_1_raw.png"))
            .exists()
    );
    assert!(
        !project
            .join(format!(".zornu/feedback/{cp_id}/ann_1_marked.png"))
            .exists()
    );
    let deleted_again = client
        .delete(format!("{base}/projects/{project_id}/feedback/{}", note.id))
        .send()
        .await
        .unwrap();
    assert_eq!(deleted_again.status(), StatusCode::NOT_FOUND);

    let (re_ct, re_body) = multipart_body(&[
        ("item_id", None, b"img1"),
        ("anchor_json", None, anchor_bytes),
        ("note", None, b"recreated after delete"),
        ("expected_seq", None, b"1"),
        ("raw.png", Some("raw.png"), png),
        ("marked.png", Some("marked.png"), png),
    ]);
    let recreated = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback"
        ))
        .header("content-type", re_ct)
        .body(re_body)
        .send()
        .await
        .unwrap();
    assert_eq!(recreated.status(), StatusCode::CREATED);
    let recreated_note: zornu_types::FeedbackNote = recreated.json().await.unwrap();
    assert_eq!(recreated_note.seq_num, 1);

    service.abort();
}

#[tokio::test]
async fn serves_distinct_asset_cover_previews_stats_and_raw_file_onboarding() {
    let temp = tempdir().unwrap();
    let state = AppState::local(temp.path().join("home")).unwrap();
    for (id, cover_bytes, role) in [
        (
            "red-card",
            b"\x89PNG\r\n\x1a\nRED_COVER".as_slice(),
            "material",
        ),
        (
            "blue-card",
            b"\x89PNG\r\n\x1a\nBLUE_COVER".as_slice(),
            "template",
        ),
    ] {
        let pkg = temp.path().join(id);
        fs::create_dir_all(pkg.join("files")).unwrap();
        fs::create_dir_all(pkg.join("previews")).unwrap();
        fs::write(pkg.join("files/payload.txt"), id.as_bytes()).unwrap();
        fs::write(pkg.join("previews/custom_cover.png"), cover_bytes).unwrap();
        fs::write(pkg.join("AGENT_GUIDE.md"), "Cover test").unwrap();
        let manifest = serde_json::json!({
            "id": id,
            "version": "1.0.0",
            "name": id,
            "role": role,
            "form": "solid",
            "modality": "2d",
            "category": "镜头与视觉",
            "tags": ["风格:赛博朋克"],
            "summary": "cover fixture",
            "files": [{"path": "files/payload.txt", "blake3": blake3::hash(id.as_bytes()).to_hex().as_str()}]
        });
        fs::write(
            pkg.join("asset.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        state.with_store(move |s| s.register(&pkg)).await.unwrap();
    }

    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");

    // [P2-4] Distinct package previews are served per asset.
    let red = client
        .get(format!("{base}/assets/red-card@1.0.0/preview"))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let blue = client
        .get(format!("{base}/assets/blue-card@1.0.0/preview"))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_ne!(red, blue);
    assert!(red.ends_with(b"RED_COVER"));
    assert!(blue.ends_with(b"BLUE_COVER"));

    // [P2-5] /api/assets/stats aggregates total, role counts, and facet counts.
    let stats: zornu_types::AssetStats = client
        .post(format!("{base}/assets/stats"))
        .json(&serde_json::json!({ "role": "material" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats.total, 2);
    assert_eq!(stats.matched, 1);
    assert_eq!(
        stats.by_role.get(&zornu_types::AssetRole::Material),
        Some(&1)
    );
    assert_eq!(stats.facets.get("tag:风格:赛博朋克"), Some(&1));

    // [P1-5] Raw .glb probe + 90-deg reorient + commit, and dirty .py secret-stripping onboarding.
    let glb_bytes = minimal_glb();
    let (glb_ct, glb_body) =
        multipart_body(&[("file", Some("cyber_sedan.glb"), glb_bytes.as_slice())]);
    let glb_probe: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", glb_ct)
        .body(glb_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(glb_probe.kind, zornu_types::OnboardKind::Model3d);
    assert!(glb_probe.tags.iter().any(|t| t.as_str() == "题材:交通载具"));
    assert_eq!(glb_probe.merged_tags[0].alias, "题材:日常跑车");
    let sheet = client
        .get(format!(
            "http://{addr}{}",
            glb_probe.preview_url.as_deref().unwrap()
        ))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert!(sheet.starts_with(b"\x89PNG\r\n\x1a\n"));

    let reoriented: zornu_types::SpatialProfile = client
        .post(format!(
            "{base}/onboarding/{}/reorient",
            glb_probe.session_id
        ))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({ "up_axis": "+Y", "forward_axis": "+X", "yaw_quarters": 1 }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reoriented.forward_axis, "+X");

    let glb_commit = client
        .post(format!("{base}/onboarding/{}/commit", glb_probe.session_id))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "cyber-sedan",
            "version": "1.0.0",
            "name": "赛博轿车",
            "role": "material",
            "form": "solid",
            "modality": "3d",
            "category": "角色与物体",
            "tags": glb_probe.tags,
            "summary": glb_probe.summary,
            "spatial_profile": reoriented,
            "strip_secrets": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(glb_commit.status(), StatusCode::CREATED);

    let fake_secret = format!("sk-{}", "9mPq8nLk7jHg6fDs5aZx4cVb3nMm2Qw1Er");
    let dirty_py = format!(
        "import os\nSUNO_API_KEY = \"{fake_secret}\"\nprint(os.environ.get('ZORNU_OUTPUT_PATH'))\n"
    );
    let (py_ct, py_body) = multipart_body(&[("file", Some("suno_dirty.py"), dirty_py.as_bytes())]);
    let py_resp_text = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", py_ct)
        .body(py_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!py_resp_text.contains(&fake_secret));
    let py_probe: zornu_types::OnboardProbeReport = serde_json::from_str(&py_resp_text).unwrap();
    assert_eq!(py_probe.secret_findings.len(), 1);
    assert_eq!(py_probe.form, zornu_types::AssetForm::Connector);

    let py_commit = client
        .post(format!("{base}/onboarding/{}/commit", py_probe.session_id))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "suno-clean",
            "version": "1.0.0",
            "name": "Suno 连接器",
            "role": "generator",
            "form": "connector",
            "modality": "code",
            "category": "声音与文字",
            "tags": ["氛围:雨夜"],
            "summary": "脱敏后的连接器",
            "provider": "suno",
            "provider_display_name": "Suno 服务",
            "strip_secrets": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(py_commit.status(), StatusCode::CREATED);

    service.abort();
}

fn dir_contains_bytes(root: &std::path::Path, needle: &[u8]) -> bool {
    let Ok(entries) = fs::read_dir(root) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if dir_contains_bytes(&p, needle) {
                return true;
            }
        } else if let Ok(bytes) = fs::read(&p)
            && bytes.windows(needle.len()).any(|w| w == needle)
        {
            return true;
        }
    }
    false
}

fn minimal_vfr_mp4() -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isomiso2mp41");
    let mut tkhd_body = vec![0u8; 84];
    tkhd_body[76..80].copy_from_slice(&(640u32 << 16).to_be_bytes());
    tkhd_body[80..84].copy_from_slice(&(360u32 << 16).to_be_bytes());
    let tkhd = mp4_box(b"tkhd", &tkhd_body);

    let mut mdhd_body = vec![0u8; 24];
    mdhd_body[12..16].copy_from_slice(&3000u32.to_be_bytes());
    mdhd_body[16..20].copy_from_slice(&6000u32.to_be_bytes());
    let mdhd = mp4_box(b"mdhd", &mdhd_body);

    let mut hdlr_body = vec![0u8; 24];
    hdlr_body[8..12].copy_from_slice(b"vide");
    let hdlr = mp4_box(b"hdlr", &hdlr_body);

    // 10 frames @ 10 fps (delta=300 ticks -> 0.0..0.9s), then 30 frames @ 30 fps (delta=100 ticks -> 1.0..1.967s).
    let mut stts_body = Vec::new();
    stts_body.extend_from_slice(&0u32.to_be_bytes());
    stts_body.extend_from_slice(&2u32.to_be_bytes());
    stts_body.extend_from_slice(&10u32.to_be_bytes());
    stts_body.extend_from_slice(&300u32.to_be_bytes());
    stts_body.extend_from_slice(&30u32.to_be_bytes());
    stts_body.extend_from_slice(&100u32.to_be_bytes());
    let stts = mp4_box(b"stts", &stts_body);
    let stbl = mp4_box(b"stbl", &stts);
    let minf = mp4_box(b"minf", &stbl);

    let mut mdia_children = Vec::new();
    mdia_children.extend_from_slice(&mdhd);
    mdia_children.extend_from_slice(&hdlr);
    mdia_children.extend_from_slice(&minf);
    let mdia = mp4_box(b"mdia", &mdia_children);

    let mut trak_children = Vec::new();
    trak_children.extend_from_slice(&tkhd);
    trak_children.extend_from_slice(&mdia);
    let trak = mp4_box(b"trak", &trak_children);
    let moov = mp4_box(b"moov", &trak);

    let mut file = ftyp;
    file.extend_from_slice(&moov);
    file
}

fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::from(id);
    let len = payload.len();
    if len < 0x7F {
        out.push(0x80 | (len as u8));
    } else {
        out.push(0x40 | ((len >> 8) as u8));
        out.push((len & 0xFF) as u8);
    }
    out.extend_from_slice(payload);
    out
}

fn minimal_webm() -> Vec<u8> {
    let header = ebml_elem(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &ebml_elem(&[0x42, 0x82], b"webm"),
    );
    let mut info_body = ebml_elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()[1..]);
    info_body.extend_from_slice(&ebml_elem(&[0x44, 0x89], &2000.0f64.to_be_bytes()));
    let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

    let mut video_meta = ebml_elem(&[0xB0], &640u16.to_be_bytes());
    video_meta.extend_from_slice(&ebml_elem(&[0xBA], &360u16.to_be_bytes()));
    let mut track_entry = ebml_elem(&[0xD7], &[1]);
    track_entry.extend_from_slice(&ebml_elem(&[0x83], &[1]));
    track_entry.extend_from_slice(&ebml_elem(&[0xE0], &video_meta));
    let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &ebml_elem(&[0xAE], &track_entry));

    let mut cluster_body = ebml_elem(&[0xE7], &[0]);
    for rel_ms in [0i16, 500, 1000] {
        let mut blk = vec![0x81];
        blk.extend_from_slice(&rel_ms.to_be_bytes());
        blk.extend_from_slice(&[0x80, 0x00]);
        cluster_body.extend_from_slice(&ebml_elem(&[0xA3], &blk));
    }
    let cluster = ebml_elem(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body);

    let mut seg_body = info;
    seg_body.extend_from_slice(&tracks);
    seg_body.extend_from_slice(&cluster);
    let mut out = header;
    out.extend_from_slice(&ebml_elem(&[0x18, 0x53, 0x80, 0x67], &seg_body));
    out
}

fn loose_gltf_and_bin() -> (Vec<u8>, Vec<u8>) {
    let mut bin = Vec::new();
    for v in [[-0.5f32, 0.0, -0.5], [0.5, 0.0, -0.5], [0.0, 1.0, 0.5]] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for idx in [0u16, 1, 2, 0] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "DroneRoot", "mesh": 0}],
        "meshes": [{"name": "DroneMesh", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"uri": "geometry.bin", "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    (serde_json::to_vec_pretty(&doc).unwrap(), bin)
}

#[tokio::test]
async fn onboarding_never_writes_plaintext_secrets_and_protects_existing_providers() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let state = AppState::local(home.clone()).unwrap();
    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");

    // 1. Pre-register an existing credential provider with custom display_name and handshake.
    client
        .post(format!("{base}/credentials/providers"))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "definition": {
                "provider": "suno",
                "display_name": "Suno Official Pro",
                "fields": ["api_key"],
                "handshake": {
                    "url": "https://api.suno.example/v1/me",
                    "field": "api_key",
                    "header": "Authorization"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    // 2. Probe a dirty script and verify ZERO plaintext bytes exist anywhere on disk before aborting!
    let raw_secret = format!("sk-live-{}", "ZeroDiskLeakSecret9876543210XyZwVuTs");
    let dirty_src = format!(
        "import os\nsuno_token = \"{raw_secret}\"\nprint(os.environ.get('ZORNU_OUTPUT_PATH'))\n"
    );
    let (ct, body) = multipart_body(&[("file", Some("suno_v2.py"), dirty_src.as_bytes())]);
    let probed: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", ct)
        .body(body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!dir_contains_bytes(&home, raw_secret.as_bytes()));

    // Abort session (simulate closing wizard) -> session folder is immediately wiped.
    let abort_res = client
        .delete(format!("{base}/onboarding/{}", probed.session_id))
        .header("x-zornu-ui", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(abort_res.status(), StatusCode::NO_CONTENT);
    assert!(
        !home
            .join("tmp")
            .join("onboard")
            .join(&probed.session_id)
            .exists()
    );

    // 3. Re-probe and attempt commit with conflicting field (`suno_token` vs existing `api_key`) -> 409 Conflict!
    let (ct2, body2) = multipart_body(&[("file", Some("suno_v2.py"), dirty_src.as_bytes())]);
    let probed2: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", ct2)
        .body(body2)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();

    let conflict = client
        .post(format!("{base}/onboarding/{}/commit", probed2.session_id))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "suno-v2",
            "version": "1.0.0",
            "name": "Suno V2",
            "role": "generator",
            "form": "connector",
            "modality": "code",
            "category": "声音与文字",
            "tags": [],
            "summary": "conflict check",
            "provider": "suno",
            "strip_secrets": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);

    // Commit reusing existing `api_key` field via `env_field_map` -> 201 Created, original provider preserved!
    let mapped_commit = client
        .post(format!("{base}/onboarding/{}/commit", probed2.session_id))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "suno-v2",
            "version": "1.0.0",
            "name": "Suno V2",
            "role": "generator",
            "form": "connector",
            "modality": "code",
            "category": "声音与文字",
            "tags": [],
            "summary": "reused provider",
            "provider": "suno",
            "env_field_map": { "api_key": "ZORNU_CRED_SUNO_TOKEN" },
            "strip_secrets": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(mapped_commit.status(), StatusCode::CREATED);

    let providers: Vec<(
        zornu_types::CredentialDefinition,
        zornu_types::CredentialStatus,
    )> = client
        .get(format!("{base}/credentials/providers"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let suno_def = &providers
        .iter()
        .find(|(d, _)| d.provider == "suno")
        .unwrap()
        .0;
    assert_eq!(suno_def.display_name, "Suno Official Pro");
    assert_eq!(suno_def.fields, vec!["api_key".to_owned()]);
    assert!(suno_def.handshake.is_some());

    // 4. Clean secret-free Python script chosen as `connector` gets valid `execution` block.
    let clean_py =
        b"import os, pathlib\npathlib.Path(os.environ['ZORNU_OUTPUT_PATH']).write_text('ok')\n";
    let (ct3, body3) = multipart_body(&[("file", Some("beat_synth.py"), clean_py.as_slice())]);
    let clean_probe: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", ct3)
        .body(body3)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let clean_commit = client
        .post(format!(
            "{base}/onboarding/{}/commit",
            clean_probe.session_id
        ))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "beat-synth",
            "version": "1.0.0",
            "name": "Beat Synth",
            "role": "generator",
            "form": "connector",
            "modality": "code",
            "category": "声音与文字",
            "tags": [],
            "summary": "clean connector",
            "strip_secrets": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(clean_commit.status(), StatusCode::CREATED);
    let clean_manifest: zornu_types::AssetManifest = client
        .get(format!("{base}/assets/beat-synth@1.0.0"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let exec = clean_manifest
        .execution
        .expect("connector must have execution");
    assert_eq!(exec.driver, zornu_types::Driver::UvScript);
    assert_eq!(exec.entry.as_str(), "files/beat_synth.py");
    assert!(!dir_contains_bytes(&home, raw_secret.as_bytes()));

    service.abort();
}

#[tokio::test]
async fn probes_vfr_mp4_native_webm_loose_gltf_and_cached_fbx_reorient() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    let project = temp.path().join("vfr_proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("vfr.mp4"), minimal_vfr_mp4()).unwrap();
    fs::write(project.join("clip.webm"), minimal_webm()).unwrap();

    // Direct EBML reader check guarantees zero dependency on external `ffprobe`.
    let mut webm_file = std::fs::File::open(project.join("clip.webm")).unwrap();
    let direct_webm = crate::media::probe_ebml_reader(&mut webm_file).expect("native webm probe");
    assert_eq!(direct_webm.width, Some(640));
    assert_eq!(direct_webm.height, Some(360));
    assert_eq!(direct_webm.duration_sec, Some(2.0));
    assert_eq!(direct_webm.frame_pts, vec![0.0, 0.5, 1.0]);

    let state = AppState::local(home.clone()).unwrap();
    let proj_dir = project.clone();
    let project_id = state
        .with_store(move |s| {
            Ok(
                s.index_project(&proj_dir, Some("VFR Film"), Some(ProjectType::Video))?
                    .manifest
                    .project_id,
            )
        })
        .await
        .unwrap();

    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");

    // 1. VFR MP4 returns per-frame PTS where frame #10 (not #20!) sits at 1.0s.
    let vfr_probe: zornu_types::MediaProbe = client
        .get(format!("{base}/projects/{project_id}/media-probe/vfr.mp4"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(vfr_probe.frame_pts.len(), 40);
    assert!((vfr_probe.frame_pts[10] - 1.0).abs() < 1e-4);

    // 2. WebM route also returns exact frame_pts.
    let webm_probe: zornu_types::MediaProbe = client
        .get(format!(
            "{base}/projects/{project_id}/media-probe/clip.webm"
        ))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(webm_probe.frame_pts, vec![0.0, 0.5, 1.0]);

    // 3. Multi-file loose .gltf + geometry.bin onboarding (uploaded with .bin first, .gltf second).
    let (gltf_json, gltf_bin) = loose_gltf_and_bin();
    let (gltf_ct, gltf_body) = multipart_body(&[
        ("file", Some("geometry.bin"), gltf_bin.as_slice()),
        ("file", Some("drone.gltf"), gltf_json.as_slice()),
    ]);
    let gltf_probe: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", gltf_ct)
        .body(gltf_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(gltf_probe.file_name, "drone.gltf");
    assert_eq!(gltf_probe.companion_files, vec!["geometry.bin".to_owned()]);
    assert_eq!(gltf_probe.triangle_count, Some(1));

    let gltf_commit = client
        .post(format!(
            "{base}/onboarding/{}/commit",
            gltf_probe.session_id
        ))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "loose-drone",
            "version": "1.0.0",
            "name": "Loose Drone",
            "role": "material",
            "form": "solid",
            "modality": "3d",
            "category": "角色与物体",
            "tags": [],
            "summary": "gltf + bin",
            "spatial_profile": gltf_probe.spatial_profile,
            "strip_secrets": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(gltf_commit.status(), StatusCode::CREATED);
    let drone_manifest: zornu_types::AssetManifest = client
        .get(format!("{base}/assets/loose-drone@1.0.0"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let paths: Vec<&str> = drone_manifest
        .files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert!(paths.contains(&"files/drone.gltf"));
    assert!(paths.contains(&"files/geometry.bin"));

    // 4. Cached geometry reorient works on .fbx / .blend sessions without falling back to glTF parser.
    let fbx_sid = "0123456789abcdef0123456789abcdef";
    let fbx_root = home.join("tmp").join("onboard").join(fbx_sid);
    fs::create_dir_all(fbx_root.join("stage").join("previews")).unwrap();
    fs::write(
        fbx_root.join("session.json"),
        serde_json::to_vec(&serde_json::json!({
            "file_name": "hero_rig.fbx",
            "companion_files": [],
            "kind": "3d",
            "suggested_auth": null,
            "suggested_driver": null
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        fbx_root.join("stage").join("mesh_cache.json"),
        serde_json::to_vec(&serde_json::json!({
            "spatial_profile": {
                "unit_scale": 1.0,
                "up_axis": "+Z",
                "forward_axis": "-Y",
                "ground_offset": 0.0,
                "host_slots": null
            },
            "verts": [[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 1.5]],
            "tris": [[0, 1, 2]]
        }))
        .unwrap(),
    )
    .unwrap();

    let fbx_reorient: zornu_types::SpatialProfile = client
        .post(format!("{base}/onboarding/{fbx_sid}/reorient"))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({ "up_axis": "+Z", "forward_axis": "+X", "yaw_quarters": 1 }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fbx_reorient.up_axis, "+Z");
    assert_eq!(fbx_reorient.forward_axis, "+X");
    let fbx_png = client
        .get(format!("{base}/onboarding/{fbx_sid}/preview"))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert!(fbx_png.starts_with(b"\x89PNG\r\n\x1a\n"));

    service.abort();
}

fn trimmed_vfr_mp4_with_elst() -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isomiso2mp41");
    let mut mvhd_body = vec![0u8; 96];
    mvhd_body[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd_body[16..20].copy_from_slice(&1500u32.to_be_bytes());
    let mvhd = mp4_box(b"mvhd", &mvhd_body);

    let mut tkhd_body = vec![0u8; 84];
    tkhd_body[76..80].copy_from_slice(&(640u32 << 16).to_be_bytes());
    tkhd_body[80..84].copy_from_slice(&(360u32 << 16).to_be_bytes());
    let tkhd = mp4_box(b"tkhd", &tkhd_body);

    // Edit list trims first 0.5s (media_time = 1500 ticks in track_scale=3000, segment_dur = 1500 in movie_scale=1000).
    let mut elst_body = Vec::new();
    elst_body.extend_from_slice(&0u32.to_be_bytes());
    elst_body.extend_from_slice(&1u32.to_be_bytes());
    elst_body.extend_from_slice(&1500u32.to_be_bytes());
    elst_body.extend_from_slice(&1500i32.to_be_bytes());
    elst_body.extend_from_slice(&1i16.to_be_bytes());
    elst_body.extend_from_slice(&0i16.to_be_bytes());
    let edts = mp4_box(b"edts", &mp4_box(b"elst", &elst_body));

    let mut mdhd_body = vec![0u8; 24];
    mdhd_body[12..16].copy_from_slice(&3000u32.to_be_bytes());
    mdhd_body[16..20].copy_from_slice(&6000u32.to_be_bytes());
    let mdhd = mp4_box(b"mdhd", &mdhd_body);

    let mut hdlr_body = vec![0u8; 24];
    hdlr_body[8..12].copy_from_slice(b"vide");
    let hdlr = mp4_box(b"hdlr", &hdlr_body);

    let mut stts_body = Vec::new();
    stts_body.extend_from_slice(&0u32.to_be_bytes());
    stts_body.extend_from_slice(&2u32.to_be_bytes());
    stts_body.extend_from_slice(&10u32.to_be_bytes());
    stts_body.extend_from_slice(&300u32.to_be_bytes());
    stts_body.extend_from_slice(&30u32.to_be_bytes());
    stts_body.extend_from_slice(&100u32.to_be_bytes());
    let stts = mp4_box(b"stts", &stts_body);
    let stbl = mp4_box(b"stbl", &stts);
    let minf = mp4_box(b"minf", &stbl);

    let mut mdia_children = Vec::new();
    mdia_children.extend_from_slice(&mdhd);
    mdia_children.extend_from_slice(&hdlr);
    mdia_children.extend_from_slice(&minf);
    let mdia = mp4_box(b"mdia", &mdia_children);

    let mut trak_children = Vec::new();
    trak_children.extend_from_slice(&tkhd);
    trak_children.extend_from_slice(&edts);
    trak_children.extend_from_slice(&mdia);
    let trak = mp4_box(b"trak", &trak_children);

    let mut moov_children = Vec::new();
    moov_children.extend_from_slice(&mvhd);
    moov_children.extend_from_slice(&trak);
    let moov = mp4_box(b"moov", &moov_children);

    let mut file = ftyp;
    file.extend_from_slice(&moov);
    file
}

fn ebml_elem_wide(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::from(id);
    let len = payload.len() as u32;
    out.push(0x10 | ((len >> 24) as u8 & 0x0F));
    out.push((len >> 16) as u8);
    out.push((len >> 8) as u8);
    out.push(len as u8);
    out.extend_from_slice(payload);
    out
}

fn webm_with_frame_count(total_frames: usize) -> Vec<u8> {
    let header = ebml_elem(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &ebml_elem(&[0x42, 0x82], b"webm"),
    );
    let dur_ms = total_frames as f64 * 10.0;
    let mut info_body = ebml_elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()[1..]);
    info_body.extend_from_slice(&ebml_elem(&[0x44, 0x89], &dur_ms.to_be_bytes()));
    let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

    let mut video_meta = ebml_elem(&[0xB0], &320u16.to_be_bytes());
    video_meta.extend_from_slice(&ebml_elem(&[0xBA], &180u16.to_be_bytes()));
    let mut track_entry = ebml_elem(&[0xD7], &[1]);
    track_entry.extend_from_slice(&ebml_elem(&[0x83], &[1]));
    track_entry.extend_from_slice(&ebml_elem(&[0xE0], &video_meta));
    let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &ebml_elem(&[0xAE], &track_entry));

    let mut seg_body = info;
    seg_body.extend_from_slice(&tracks);
    let per_cluster = 1000usize;
    let mut written = 0usize;
    while written < total_frames {
        let batch = (total_frames - written).min(per_cluster);
        let base_ms = (written as u32) * 10;
        let mut cluster_body = ebml_elem(&[0xE7], &base_ms.to_be_bytes());
        for i in 0..batch {
            let rel_ms = (i as i16) * 10;
            let mut blk = vec![0x81];
            blk.extend_from_slice(&rel_ms.to_be_bytes());
            blk.extend_from_slice(&[0x80]);
            cluster_body.extend_from_slice(&ebml_elem(&[0xA3], &blk));
        }
        seg_body.extend_from_slice(&ebml_elem_wide(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body));
        written += batch;
    }

    let mut out = header;
    out.extend_from_slice(&ebml_elem_wide(&[0x18, 0x53, 0x80, 0x67], &seg_body));
    out
}

#[tokio::test]
async fn guards_concurrent_search_trimmed_vfr_long_webm_time_only_anchor_and_subdir_onboarding() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    let project = temp.path().join("edit_proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("trimmed.mp4"), trimmed_vfr_mp4_with_elst()).unwrap();
    fs::write(
        project.join("long120k.webm"),
        webm_with_frame_count(120_120),
    )
    .unwrap();

    // 120,120-frame WebM returns ALL 120,120 timestamps (never clamped at 119,999!).
    let mut long_webm = std::fs::File::open(project.join("long120k.webm")).unwrap();
    let long_probe = crate::media::probe_ebml_reader(&mut long_webm).unwrap();
    assert_eq!(long_probe.frame_pts.len(), 120_120);
    assert!((long_probe.frame_pts[120_119] - 1201.19).abs() < 1e-3);

    // 500,005-frame WebM (> MAX_FRAME_PTS) drops `frame_pts` cleanly to avoid tail clamp/backjump.
    fs::write(project.join("huge.webm"), webm_with_frame_count(500_005)).unwrap();
    let mut huge_webm = std::fs::File::open(project.join("huge.webm")).unwrap();
    let huge_probe = crate::media::probe_ebml_reader(&mut huge_webm).unwrap();
    assert!(huge_probe.frame_pts.is_empty());
    assert_eq!(huge_probe.fps, Some(100.0));

    let state = AppState::local(home.clone()).unwrap();
    let proj_dir = project.clone();
    let (project_id, cp_id) = state
        .with_store(move |s| {
            let snap =
                s.index_project(&proj_dir, Some("Trimmed Film"), Some(ProjectType::Video))?;
            let cp = s.push_checkpoint(
                &proj_dir,
                "Trimmed CP",
                "edit list + time-only anchor",
                vec![zornu_types::DeliverableItem::Video {
                    id: "trim_vid".into(),
                    title: "Trimmed VFR".into(),
                    path: "trimmed.mp4".parse().unwrap(),
                    fps: None,
                    duration_sec: None,
                }],
                None,
            )?;
            Ok((snap.manifest.project_id, cp.id.as_str().to_owned()))
        })
        .await
        .unwrap();

    let (addr, service) = host(state).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let base = format!("http://{addr}/api");

    // 1. Trimmed VFR MP4 (0.5s trimmed off start) maps t=1.0s to F#20 (not F#10!).
    let trimmed_probe: zornu_types::MediaProbe = client
        .get(format!(
            "{base}/projects/{project_id}/media-probe/trimmed.mp4"
        ))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(trimmed_probe.duration_sec, Some(1.5));
    assert_eq!(trimmed_probe.frame_pts.len(), 35);
    assert!((trimmed_probe.frame_pts[20] - 1.0).abs() < 1e-4);

    // 2. Time-only video_frame (`frame` omitted) persists `time_sec` in SQLite for seek-back!
    let time_only_anchor =
        br#"{"kind":"spatial2d","video_frame":{"time_sec":1.05},"shape":{"tool":"pin","x":0.4,"y":0.6}}"#;
    let (fb_ct, fb_body) = multipart_body(&[
        ("item_id", None, b"trim_vid"),
        ("anchor_json", None, time_only_anchor),
        ("note", None, "无帧率仍保留秒数".as_bytes()),
    ]);
    let saved_note: zornu_types::FeedbackNote = client
        .post(format!(
            "{base}/projects/{project_id}/checkpoints/{cp_id}/feedback"
        ))
        .header("content-type", fb_ct)
        .body(fb_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    match saved_note.anchor {
        zornu_types::FeedbackAnchor::Spatial2d { video_frame, .. } => {
            let vf = video_frame.expect("video_frame persisted");
            assert_eq!(vf.frame, None);
            assert!((vf.time_sec - 1.05).abs() < 1e-6);
        }
        other => panic!("unexpected anchor: {other:?}"),
    }

    // 3. Multi-file glTF with `textures/cover.png` + concurrent `zornu search` (`AppState::local`) mid-wizard!
    let (_, gltf_bin) = loose_gltf_and_bin();
    let tex_gltf = serde_json::to_vec_pretty(&serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "TexturedDrone", "mesh": 0}],
        "meshes": [{"name": "DroneMesh", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"uri": "geometry.bin", "byteLength": gltf_bin.len()}],
        "images": [{"uri": "textures/cover.png"}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    }))
    .unwrap();
    let tex_png = b"\x89PNG\r\n\x1a\nTEXTURE_DATA".to_vec();
    let (tex_ct, tex_body) = multipart_body(&[
        (
            "paths",
            None,
            br#"["pkg_root/drone_tex.gltf","pkg_root/geometry.bin","pkg_root/textures/cover.png"]"#,
        ),
        ("file", Some("drone_tex.gltf"), tex_gltf.as_slice()),
        ("file", Some("geometry.bin"), gltf_bin.as_slice()),
        ("file", Some("cover.png"), tex_png.as_slice()),
    ]);
    let tex_probe: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", tex_ct)
        .body(tex_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tex_probe.file_name, "drone_tex.gltf");
    assert!(
        tex_probe
            .companion_files
            .contains(&"textures/cover.png".to_owned())
    );

    // Concurrent read-only CLI search (`AppState::local` + `mcp::call`) MUST NOT delete active onboarding session!
    let cli_state = AppState::local(home.clone()).unwrap();
    let search_call = zornu_types::ToolCall::Search(zornu_types::SearchRequest {
        limit: Some(1),
        ..Default::default()
    });
    crate::mcp::call(&cli_state, search_call).await.unwrap();

    let tex_commit = client
        .post(format!("{base}/onboarding/{}/commit", tex_probe.session_id))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "textured-drone",
            "version": "1.0.0",
            "name": "Textured Drone",
            "role": "material",
            "form": "solid",
            "modality": "3d",
            "category": "角色与物体",
            "tags": [],
            "summary": "subdir texture check",
            "spatial_profile": tex_probe.spatial_profile,
            "strip_secrets": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(tex_commit.status(), StatusCode::CREATED);

    let fetched_tex = client
        .get(format!(
            "{base}/assets/textured-drone@1.0.0/files/files/textures/cover.png"
        ))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(fetched_tex.as_ref(), tex_png.as_slice());

    // Flat multi-select (no `paths` field) ALSO auto-aligns `cover.png` -> `textures/cover.png` from glTF URI!
    let (flat_ct, flat_body) = multipart_body(&[
        ("file", Some("drone_flat.gltf"), tex_gltf.as_slice()),
        ("file", Some("geometry.bin"), gltf_bin.as_slice()),
        ("file", Some("cover.png"), tex_png.as_slice()),
    ]);
    let flat_probe: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", flat_ct)
        .body(flat_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        flat_probe
            .companion_files
            .contains(&"textures/cover.png".to_owned())
    );
    client
        .delete(format!("{base}/onboarding/{}", flat_probe.session_id))
        .header("x-zornu-ui", "1")
        .send()
        .await
        .unwrap();

    // 4. Multi-file scripts where ONLY companion `lib/helper.py` holds a secret still populate connector `auth`!
    let main_py = b"from lib.helper import run\nif __name__ == '__main__':\n    run()\n";
    let helper_secret = format!("sk-{}", "CompanionOnlySecretKey1234567890AbCdEf");
    let helper_py = format!(
        "import os, pathlib\nSUNO_API_KEY = \"{helper_secret}\"\ndef run():\n    pathlib.Path(os.environ['ZORNU_OUTPUT_PATH']).write_text(SUNO_API_KEY)\n"
    );
    let (comp_ct, comp_body) = multipart_body(&[
        ("paths", None, br#"["entry.py","lib/helper.py"]"#),
        ("file", Some("entry.py"), main_py.as_slice()),
        ("file", Some("helper.py"), helper_py.as_bytes()),
    ]);
    let comp_probe: zornu_types::OnboardProbeReport = client
        .post(format!("{base}/onboarding/probe"))
        .header("x-zornu-ui", "1")
        .header("content-type", comp_ct)
        .body(comp_body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(comp_probe.file_name, "entry.py");
    assert_eq!(comp_probe.form, zornu_types::AssetForm::Connector);
    let sa = comp_probe
        .suggested_auth
        .as_ref()
        .expect("companion secret synthesizes suggested_auth");
    assert_eq!(sa.provider, "suno");
    assert_eq!(
        sa.env_map.get("suno_api_key").map(String::as_str),
        Some("ZORNU_CRED_SUNO_API_KEY")
    );

    let comp_commit = client
        .post(format!(
            "{base}/onboarding/{}/commit",
            comp_probe.session_id
        ))
        .header("x-zornu-ui", "1")
        .json(&serde_json::json!({
            "id": "multi-py-conn",
            "version": "1.0.0",
            "name": "Multi Py Connector",
            "role": "generator",
            "form": "connector",
            "modality": "code",
            "category": "声音与文字",
            "tags": [],
            "summary": "companion secret connector",
            "provider": "suno-multi",
            "strip_secrets": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(comp_commit.status(), StatusCode::CREATED);
    let comp_manifest: zornu_types::AssetManifest = client
        .get(format!("{base}/assets/multi-py-conn@1.0.0"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let auth = comp_manifest
        .auth
        .expect("connector manifest must include auth mapping");
    assert_eq!(auth.provider, "suno-multi");
    assert_eq!(
        auth.env_map.get("suno_api_key").map(String::as_str),
        Some("ZORNU_CRED_SUNO_API_KEY")
    );
    assert!(!dir_contains_bytes(&home, helper_secret.as_bytes()));

    service.abort();
}
