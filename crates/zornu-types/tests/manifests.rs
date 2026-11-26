use std::fmt::Debug;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use zornu_types::{
    AssetForm, AssetManifest, AssetRole, DeliverableItem, FeedbackAnchor, ProjectAsset,
    ProjectManifest, ProjectType, Shape2d, VideoFrameRef,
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
fn game_and_video_projects_from_both_specs() {
    let game: ProjectManifest = round_trip(example_after(DEV_SPEC, "### 4.2 "));
    assert_eq!(game.project_type, ProjectType::Game);
    assert_eq!(game.assets.len(), 3);
    assert!(matches!(game.assets[0], ProjectAsset::Pending { .. }));
    assert!(matches!(game.assets[1], ProjectAsset::Copied { .. }));
    assert_eq!(game.entries.len(), 2);
    assert_eq!(game.checkpoints[0].items.len(), 5);
    assert!(matches!(
        game.checkpoints[0].items[0],
        DeliverableItem::Link { .. }
    ));

    let film: ProjectManifest = round_trip(example_after(REQ_SPEC, "### 4.3 "));
    assert_eq!(film.project_type, ProjectType::Video);
    assert_eq!(film.assets.len(), 4);
    assert!(matches!(
        &film.assets[0],
        ProjectAsset::Pending { uid, .. } if uid == "tmpl-follow-cam@1.0.0"
    ));
    assert!(matches!(
        &film.assets[1],
        ProjectAsset::Copied { uid, .. } if uid == "tmpl-rain-chase-workflow@1.0.0"
    ));
    assert_eq!(film.checkpoints[0].items.len(), 5);
}

#[test]
fn template_skill_and_tool_roles_validate_and_unknown_roles_fail() {
    let mut asset: Value = serde_json::from_str(example_after(DEV_SPEC, "### 4.1 ")).unwrap();
    for (raw, expected) in [
        ("template", AssetRole::Template),
        ("skill", AssetRole::Skill),
        ("tool", AssetRole::Tool),
    ] {
        asset["role"] = raw.into();
        assert_eq!(
            serde_json::from_value::<AssetManifest>(asset.clone())
                .unwrap()
                .role,
            expected
        );
    }
    asset["role"] = "other".into();
    assert!(serde_json::from_value::<AssetManifest>(asset).is_err());
}

#[test]
fn multimodal_feedback_anchors_round_trip() {
    let anchors = [
        FeedbackAnchor::Spatial2d {
            video_frame: Some(VideoFrameRef {
                frame: 192,
                time_sec: 6.4,
            }),
            shape: Shape2d::Rect {
                x: 0.72,
                y: 0.18,
                w: 0.16,
                h: 0.12,
            },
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
    assert!(serde_json::from_value::<FeedbackAnchor>(json!({"kind": "unknown"})).is_err());
}
