use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct VideoFrameRef {
    pub frame: u32,
    pub time_sec: f64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Shape2d {
    Pin {
        x: f64,
        y: f64,
    },
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Arrow {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Pen {
        points: Vec<[f64; 2]>,
    },
    Eyedropper {
        x: f64,
        y: f64,
        hex: String,
        luminance_pct: u8,
    },
    Ruler {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        pixel_len: u32,
        frame_ratio_pct: f32,
    },
}

/// 阶段看板中图片、视频帧/区间、音频波形与 3D 模型表面的精准批注定位锚点。
#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FeedbackAnchor {
    Spatial2d {
        #[ts(optional = nullable)]
        video_frame: Option<VideoFrameRef>,
        shape: Shape2d,
    },
    VideoRange {
        start_sec: f64,
        end_sec: f64,
        start_frame: u32,
        end_frame: u32,
    },
    AudioRange {
        start_sec: f64,
        end_sec: f64,
    },
    Surface3d {
        mesh_name: String,
        local_xyz: [f64; 3],
        world_xyz: [f64; 3],
        normal: [f64; 3],
        camera_orbit: [f64; 2],
    },
}
