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
