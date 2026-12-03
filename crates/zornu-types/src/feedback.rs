use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use ts_rs::TS;

use crate::{HexColor, NormalizedCoord};

mod non_neg_f64 {
    use super::*;

    pub(super) fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(*value)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        let value = f64::deserialize(d)?;
        if value.is_finite() && value >= 0.0 {
            Ok(if value == 0.0 { 0.0 } else { value })
        } else {
            Err(de::Error::custom("秒数必须为大于等于 0 的有限数值"))
        }
    }
}

mod non_neg_f32 {
    use super::*;

    pub(super) fn serialize<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f32(*value)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
        let value = f32::deserialize(d)?;
        if value.is_finite() && value >= 0.0 {
            Ok(if value == 0.0 { 0.0 } else { value })
        } else {
            Err(de::Error::custom("百分比必须为大于等于 0 的有限数值"))
        }
    }
}

mod pct_u8 {
    use super::*;

    pub(super) fn serialize<S: Serializer>(value: &u8, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(*value)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
        let value = u8::deserialize(d)?;
        if value <= 100 {
            Ok(value)
        } else {
            Err(de::Error::custom("明度百分比必须介于 0 和 100 之间"))
        }
    }
}

mod stroke_points {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        points: &[[NormalizedCoord; 2]],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        points.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<[NormalizedCoord; 2]>, D::Error> {
        let points = Vec::<[NormalizedCoord; 2]>::deserialize(d)?;
        if points.is_empty() {
            Err(de::Error::custom("自由画笔批注至少需要包含 1 个坐标点"))
        } else {
            Ok(points)
        }
    }
}

mod extra_strokes {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        strokes: &[Vec<[NormalizedCoord; 2]>],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        strokes.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<Vec<[NormalizedCoord; 2]>>, D::Error> {
        let strokes = Vec::<Vec<[NormalizedCoord; 2]>>::deserialize(d)?;
        if strokes.iter().any(Vec::is_empty) {
            Err(de::Error::custom("自由画笔的每一笔至少需要包含 1 个坐标点"))
        } else {
            Ok(strokes)
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct VideoFrameRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub frame: Option<u32>,
    #[serde(with = "non_neg_f64")]
    #[schemars(with = "f64", range(min = 0.0))]
    #[ts(as = "f64")]
    pub time_sec: f64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Shape2d {
    Pin {
        x: NormalizedCoord,
        y: NormalizedCoord,
    },
    Rect {
        x: NormalizedCoord,
        y: NormalizedCoord,
        w: NormalizedCoord,
        h: NormalizedCoord,
    },
    Arrow {
        x1: NormalizedCoord,
        y1: NormalizedCoord,
        x2: NormalizedCoord,
        y2: NormalizedCoord,
    },
    Pen {
        #[serde(with = "stroke_points")]
        #[schemars(with = "Vec<[NormalizedCoord; 2]>", length(min = 1))]
        #[ts(as = "Vec<[NormalizedCoord; 2]>")]
        points: Vec<[NormalizedCoord; 2]>,
        /// 提交前在同一帧或图片上追加的后续多笔独立轨迹（兼容单笔老数据时省略）。
        #[serde(default, skip_serializing_if = "Vec::is_empty", with = "extra_strokes")]
        #[schemars(with = "Vec<Vec<[NormalizedCoord; 2]>>")]
        #[ts(as = "Option<Vec<Vec<[NormalizedCoord; 2]>>>", optional)]
        strokes: Vec<Vec<[NormalizedCoord; 2]>>,
    },
    Eyedropper {
        x: NormalizedCoord,
        y: NormalizedCoord,
        hex: HexColor,
        #[serde(with = "pct_u8")]
        #[schemars(with = "u8", range(max = 100))]
        #[ts(as = "u8")]
        luminance_pct: u8,
    },
    Ruler {
        x1: NormalizedCoord,
        y1: NormalizedCoord,
        x2: NormalizedCoord,
        y2: NormalizedCoord,
        pixel_len: u32,
        #[serde(with = "non_neg_f32")]
        #[schemars(with = "f32", range(min = 0.0))]
        #[ts(as = "f32")]
        frame_ratio_pct: f32,
    },
}

/// 阶段看板中图片、视频帧/区间、音频波形与 3D 模型表面的精准批注定位锚点。
#[derive(Debug, PartialEq, Serialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FeedbackAnchor {
    Spatial2d {
        #[ts(optional = nullable)]
        video_frame: Option<VideoFrameRef>,
        shape: Shape2d,
    },
    VideoRange {
        #[schemars(range(min = 0.0))]
        start_sec: f64,
        #[schemars(range(min = 0.0))]
        end_sec: f64,
        start_frame: u32,
        end_frame: u32,
    },
    AudioRange {
        #[schemars(range(min = 0.0))]
        start_sec: f64,
        #[schemars(range(min = 0.0))]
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

impl<'de> Deserialize<'de> for FeedbackAnchor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case")]
        enum Wire {
            Spatial2d {
                video_frame: Option<VideoFrameRef>,
                shape: Shape2d,
            },
            VideoRange {
                #[serde(deserialize_with = "non_neg_f64::deserialize")]
                start_sec: f64,
                #[serde(deserialize_with = "non_neg_f64::deserialize")]
                end_sec: f64,
                start_frame: u32,
                end_frame: u32,
            },
            AudioRange {
                #[serde(deserialize_with = "non_neg_f64::deserialize")]
                start_sec: f64,
                #[serde(deserialize_with = "non_neg_f64::deserialize")]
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

        match Wire::deserialize(deserializer)? {
            Wire::Spatial2d { video_frame, shape } => Ok(Self::Spatial2d { video_frame, shape }),
            Wire::VideoRange {
                start_sec,
                end_sec,
                start_frame,
                end_frame,
            } => {
                if end_sec < start_sec || end_frame < start_frame {
                    return Err(de::Error::custom(
                        "视频区间批注的结束时间与结束帧不能早于起始位置",
                    ));
                }
                Ok(Self::VideoRange {
                    start_sec,
                    end_sec,
                    start_frame,
                    end_frame,
                })
            }
            Wire::AudioRange { start_sec, end_sec } => {
                if end_sec < start_sec {
                    return Err(de::Error::custom("音频区间批注的结束时间不能早于起始时间"));
                }
                Ok(Self::AudioRange { start_sec, end_sec })
            }
            Wire::Surface3d {
                mesh_name,
                local_xyz,
                world_xyz,
                normal,
                camera_orbit,
            } => {
                if mesh_name.trim().is_empty() {
                    return Err(de::Error::custom("3D 表面批注的 mesh_name 不能为空"));
                }
                Ok(Self::Surface3d {
                    mesh_name,
                    local_xyz,
                    world_xyz,
                    normal,
                    camera_orbit,
                })
            }
        }
    }
}
