use std::fmt::Debug;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use zornu_types::{
    AssetFile, AssetForm, AssetManifest, AssetRole, CheckpointId, DeliverableItem, FeedbackAnchor,
    HexColor, NormalizedCoord, ProjectAsset, ProjectManifest, ProjectType, SafeRelPath, Shape2d,
    VideoFrameRef,
};

const DEV_SPEC: &str = include_str!("../../../docs/zornu开发文档.md");
const REQ_SPEC: &str = include_str!("../../../docs/zornu需求文档.md");

fn example_after<'a>(doc: &'a str, heading: &str) -> &'a str {
    doc.split_once(heading)
        .and_then(|(_, section)| section.split_once("```json"))
        .and_then(|(_, block)| block.split_once("```"))
        .expect("spec contains the manifest example")
        .0
}

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(example: &str) -> T {
    let manifest: T = serde_json::from_str(example).unwrap();
    let serialized = serde_json::to_value(&manifest).unwrap();
    assert_eq!(manifest, serde_json::from_value::<T>(serialized).unwrap());
    manifest
}

#[test]
fn connector_asset_from_the_dev_spec() {
    let asset: AssetManifest = round_trip(example_after(DEV_SPEC, "### 4.1 "));
    assert_eq!(asset.role, AssetRole::Generator);
    assert_eq!(asset.form, AssetForm::Connector);
    assert_eq!(asset.auth.unwrap().provider, "suno");
    assert_eq!(asset.params.unwrap()["bpm"].default, 108);
}

#[test]
fn game_project_from_dev_spec() {
    let game: ProjectManifest = round_trip(example_after(DEV_SPEC, "### 4.2 "));
    assert_eq!(game.project_type, ProjectType::Game);
    assert_eq!(game.assets.len(), 3);
    assert!(matches!(game.assets[0], ProjectAsset::Pending { .. }));
    assert!(matches!(game.assets[1], ProjectAsset::Copied { .. }));
    assert_eq!(game.entries.len(), 2);
    assert_eq!(game.checkpoints[0].id.as_str(), "cp_03");
    assert_eq!(game.checkpoints[0].items.len(), 5);
    assert!(matches!(
        game.checkpoints[0].items[0],
        DeliverableItem::Link { .. }
    ));
}

#[test]
fn video_project_from_req_spec() {
    let film: ProjectManifest = round_trip(example_after(REQ_SPEC, "### 4.3 "));
    assert_eq!(film.project_type, ProjectType::Video);
    assert_eq!(film.assets.len(), 4);
    assert!(matches!(
        &film.assets[0],
        ProjectAsset::Pending { uid, .. } if uid.as_str() == "tmpl-follow-cam@1.0.0"
    ));
    assert!(matches!(
        &film.assets[1],
        ProjectAsset::Copied { uid, .. } if uid.as_str() == "tmpl-rain-chase-workflow@1.0.0"
    ));
    assert_eq!(film.checkpoints[0].id.as_str(), "cp_04");
    assert_eq!(film.checkpoints[0].items.len(), 5);
}

#[test]
fn legacy_used_assets_are_preserved_as_copied_assets() {
    let used_assets = [
        json!({"uid": "mat-biped-robot@1.2.0", "copied_to": "public/models/robot", "source_hash": "a".repeat(64), "note": "主角"}),
        json!({"uid": "ctrl-vehicle@1.0.0", "copied_to": "src/vehicle", "source_hash": "b".repeat(64), "note": null}),
    ];
    let mut legacy = json!({
        "project_id": "proj_neon_dodge", "name": "雨夜街头", "project_type": "game",
        "summary": "街头闪避 Demo", "used_assets": used_assets
    });
    let project: ProjectManifest = serde_json::from_value(legacy.clone()).unwrap();

    let saved = serde_json::to_value(project).unwrap();
    let expected = used_assets.map(|mut asset| {
        asset["state"] = json!("copied");
        asset
    });
    assert_eq!(saved["assets"], json!(expected));
    assert!(saved.get("used_assets").is_none());

    legacy["assets"] = json!([]);
    assert!(serde_json::from_value::<ProjectManifest>(legacy).is_err());
}

#[test]
fn all_asset_roles_round_trip_and_unknown_roles_fail() {
    let mut asset: Value = serde_json::from_str(example_after(DEV_SPEC, "### 4.1 ")).unwrap();
    for (raw, expected) in [
        ("material", AssetRole::Material),
        ("template", AssetRole::Template),
        ("skill", AssetRole::Skill),
        ("generator", AssetRole::Generator),
        ("controller", AssetRole::Controller),
        ("tool", AssetRole::Tool),
    ] {
        asset["role"] = raw.into();
        let parsed = serde_json::from_value::<AssetManifest>(asset.clone()).unwrap();
        assert_eq!(parsed.role, expected);
        assert_eq!(serde_json::to_value(parsed.role).unwrap(), raw);
    }
    asset["role"] = "other".into();
    assert!(serde_json::from_value::<AssetManifest>(asset).is_err());
}

#[test]
fn ids_references_and_tags_are_checked_at_boundaries() {
    let mut asset: Value = serde_json::from_str(example_after(DEV_SPEC, "### 4.1 ")).unwrap();
    asset["parent_uid"] = json!("mat-robot@1.2.0-rc.1+film");
    let parsed: AssetManifest = serde_json::from_value(asset.clone()).unwrap();
    let uid = parsed.parent_uid.unwrap();
    assert_eq!(uid.parts(), ("mat-robot", "1.2.0-rc.1+film"));
    assert_eq!(parsed.tags[0].value(), "城市");

    for bad_id in ["", ".", "..", ".git", ".zornu", "robot.", "CON", "a/b"] {
        asset["id"] = json!(bad_id);
        assert!(
            serde_json::from_value::<AssetManifest>(asset.clone()).is_err(),
            "{bad_id}"
        );
        assert!(bad_id.parse::<CheckpointId>().is_err(), "{bad_id}");
    }
    asset["id"] = json!("conn-synth-music");
    assert_eq!("cp_04".parse::<CheckpointId>().unwrap().as_str(), "cp_04");

    for bad_uid in ["mat-robot@1.2", ".git@1.0.0", "CON@1.0.0"] {
        asset["parent_uid"] = json!(bad_uid);
        assert!(
            serde_json::from_value::<AssetManifest>(asset.clone()).is_err(),
            "{bad_uid}"
        );
    }
    asset["parent_uid"] = Value::Null;
    for tag in ["用途:交通", "题材:　"] {
        asset["tags"] = json!([tag]);
        assert!(
            serde_json::from_value::<AssetManifest>(asset.clone()).is_err(),
            "{tag}"
        );
    }
}

#[test]
fn manifest_paths_normalize_equivalents_and_reject_escapes() {
    let file = |path: &str| {
        serde_json::from_value::<AssetFile>(json!({"path": path, "blake3": "0".repeat(64)}))
    };
    assert_eq!(
        file(r"素材\robot.glb").unwrap().path.as_str(),
        "素材/robot.glb"
    );

    let canonical_dir: SafeRelPath = "scripts/vehicle/".parse().unwrap();
    for equivalent in [
        "./scripts/vehicle/",
        r".\scripts\\.\vehicle\",
        "scripts//vehicle///",
        "scripts/vehicle/.",
    ] {
        let parsed: SafeRelPath = equivalent.parse().unwrap();
        assert_eq!(parsed, canonical_dir, "{equivalent}");
    }
    assert_eq!(
        "./files//./fetch_music.py"
            .parse::<SafeRelPath>()
            .unwrap()
            .as_str(),
        "files/fetch_music.py"
    );

    for path in [
        "",
        ".",
        "./.",
        r"assets\..\outside",
        "assets/.../outside",
        "/outside",
        r"C:outside",
        r"\\server\share",
        "files/NUL.png",
    ] {
        assert!(file(path).is_err(), "{path}");
    }
}

#[test]
fn multimodal_feedback_anchors_round_trip_and_enforce_invariants() {
    assert_eq!("#07080b".parse::<HexColor>().unwrap().as_str(), "#07080B");
    assert_eq!(NormalizedCoord::try_from(-0.0).unwrap().get(), 0.0);

    let anchors = [
        FeedbackAnchor::Spatial2d {
            video_frame: Some(VideoFrameRef {
                frame: Some(192),
                time_sec: 6.4,
            }),
            shape: Shape2d::Rect {
                x: 0.0.try_into().unwrap(),
                y: 0.18.try_into().unwrap(),
                w: 1.0.try_into().unwrap(),
                h: 0.12.try_into().unwrap(),
            },
        },
        FeedbackAnchor::Spatial2d {
            video_frame: Some(VideoFrameRef {
                frame: None,
                time_sec: 1.25,
            }),
            shape: Shape2d::Pin {
                x: 0.5.try_into().unwrap(),
                y: 0.5.try_into().unwrap(),
            },
        },
        FeedbackAnchor::Spatial2d {
            video_frame: None,
            shape: Shape2d::Pen {
                points: vec![[0.2.try_into().unwrap(), 0.3.try_into().unwrap()]],
                strokes: vec![vec![
                    [0.5.try_into().unwrap(), 0.6.try_into().unwrap()],
                    [0.7.try_into().unwrap(), 0.8.try_into().unwrap()],
                ]],
            },
        },
        FeedbackAnchor::Spatial2d {
            video_frame: None,
            shape: Shape2d::Eyedropper {
                x: 0.5.try_into().unwrap(),
                y: 0.5.try_into().unwrap(),
                hex: "#07080b".parse().unwrap(),
                luminance_pct: 100,
            },
        },
        FeedbackAnchor::VideoRange {
            start_sec: 1.0,
            end_sec: 2.0,
            start_frame: 30,
            end_frame: 60,
        },
        FeedbackAnchor::AudioRange {
            start_sec: 5.0,
            end_sec: 8.5,
        },
        FeedbackAnchor::Surface3d {
            mesh_name: "Wheel_FR".into(),
            local_xyz: [0.42, 0.18, -0.31],
            world_xyz: [4.1, 0.18, -2.6],
            normal: [0.0, 1.0, 0.0],
            camera_orbit: [-0.58, 0.32],
        },
    ];
    for anchor in anchors {
        let raw = serde_json::to_string(&anchor).unwrap();
        assert_eq!(
            anchor,
            serde_json::from_str::<FeedbackAnchor>(&raw).unwrap()
        );
    }

    for invalid in [
        json!({"kind": "unknown"}),
        json!({"kind": "spatial2d", "shape": {"tool": "pen", "points": [[0.4, 1.01]]}}),
        json!({"kind": "spatial2d", "shape": {"tool": "pen", "points": []}}),
        json!({"kind": "spatial2d", "shape": {"tool": "pen", "points": [[0.2, 0.3]], "strokes": [[]]}}),
        json!({"kind": "spatial2d", "shape": {"tool": "eyedropper", "x": 0.2, "y": 0.3, "hex": "07080B", "luminance_pct": 12}}),
        json!({"kind": "spatial2d", "shape": {"tool": "eyedropper", "x": 0.2, "y": 0.3, "hex": "#07080B", "luminance_pct": 101}}),
        json!({"kind": "video_range", "start_sec": 8.0, "end_sec": 3.0, "start_frame": 30, "end_frame": 60}),
        json!({"kind": "video_range", "start_sec": 1.0, "end_sec": 3.0, "start_frame": 90, "end_frame": 60}),
        json!({"kind": "audio_range", "start_sec": -1.0, "end_sec": 3.0}),
        json!({"kind": "audio_range", "start_sec": 9.0, "end_sec": 3.0}),
        json!({"kind": "surface3d", "mesh_name": "   ", "local_xyz": [0.0, 0.0, 0.0], "world_xyz": [0.0, 0.0, 0.0], "normal": [0.0, 1.0, 0.0], "camera_orbit": [0.0, 0.0]}),
    ] {
        assert!(
            serde_json::from_value::<FeedbackAnchor>(invalid.clone()).is_err(),
            "{invalid}"
        );
    }
}
