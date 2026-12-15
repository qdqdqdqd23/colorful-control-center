//! 本地自定义配置独立于当前档位。调用方持 HAL 写锁协调保存与显式切档。
use super::{CurveKind, CurvePoints, FAN_MODE_CUSTOM, FanProfile, profile, rpm};
use crate::hal::Hal;
use anyhow::{Context, Result, ensure};
use ccc_core::fan::OemCurvePoints;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::PathBuf};

pub(crate) const RECORD_NAME: &str = "custom-fan-curves.json";
const TWO_POINT_FANS: [&str; 3] = ["cpu", "gpu1", "gpu2"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Curves {
    TwoPoint {
        curves: BTreeMap<String, CurvePoints>,
    },
    RpmTable {
        curves: rpm::Curves,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Configuration {
    pub(crate) revision: String,
    pub(crate) saved: Option<Curves>,
    pub(crate) pending: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    #[serde(flatten)]
    firmware: FanProfile,
    pub(crate) mode_revision: Option<String>,
    mode_error: Option<String>,
    pub(crate) custom: Option<Configuration>,
    custom_error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ModeRequest {
    pub(crate) mode: u8,
    pub(crate) expected_revision: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub(crate) custom_revision: Option<String>,
}

fn current_preset(hal: &Hal) -> Result<u8> {
    hal.with_dchu(|io| crate::powerctl::mode::current_mode(io))
        .context("读取风扇档位对应的电源预设")
}

fn mode_revision(profile: &FanProfile, power_mode: u8) -> String {
    let source = [profile.current_mode, profile.selected_mode, power_mode];
    format!("{:x}", Sha256::digest(source))
}

pub(crate) struct Store(pub(crate) PathBuf);

impl Store {
    fn load(&self) -> Result<Option<Curves>> {
        match fs::read(&self.0) {
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).context("自定义风扇配置格式无效")?,
            )),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).context("无法读取本地自定义风扇配置"),
        }
    }

    fn configuration(
        &self,
        profile: &FanProfile,
        preset: Option<u8>,
    ) -> Result<Configuration> {
        if let Some(error) = &profile.curve_read_error {
            anyhow::bail!("{error}");
        }
        let preset = if profile.curve_kind == CurveKind::RpmTable {
            Some(preset.context("读取当前预设的 RPM 曲线目标失败")?)
        } else {
            None
        };
        let saved = self.load()?;
        let pending = saved.as_ref().is_some_and(|value| value.differs_from(profile));
        let anchors: Vec<_> = profile
            .fans
            .iter()
            .map(|fan| (fan.d1_raw, fan.d4_raw))
            .collect();
        let source = serde_json::to_vec(&(
            profile.curve_kind,
            &profile.fans,
            anchors,
            &profile.rpm_fans,
            &saved,
            preset,
        ))?;
        Ok(Configuration {
            revision: format!("{:x}", Sha256::digest(source)),
            saved,
            pending,
        })
    }

    pub(crate) fn read(&self, hal: &Hal) -> Result<View> {
        let firmware = super::read_profile(hal)?;
        let power_mode = current_preset(hal);
        let preset = power_mode.as_ref().ok().copied();
        let (mode_revision, mode_error) =
            match power_mode {
                Ok(mode) => (Some(mode_revision(&firmware, mode)), None),
                Err(error) => (None, Some(format!("{error:#}"))),
            };
        let (custom, custom_error) =
            if firmware.custom_supported && firmware.curve_read_error.is_none() {
                match self.configuration(&firmware, preset) {
                    Ok(configuration) => (Some(configuration), None),
                    Err(error) => (None, Some(format!("{error:#}"))),
                }
            } else {
                (None, None)
            };
        Ok(View {
            firmware,
            mode_revision,
            mode_error,
            custom,
            custom_error,
        })
    }

    pub(crate) fn save(&self, hal: &Hal, expected: &str, changes: Curves) -> Result<()> {
        let profile = super::read_profile(hal)?;
        ensure!(profile.custom_supported, "固件未声明支持自定义风扇表");
        ensure!(!changes.is_empty(), "没有修改的风扇曲线");
        let preset = (profile.curve_kind == CurveKind::RpmTable)
            .then(|| current_preset(hal))
            .transpose()?;
        let current = self.configuration(&profile, preset)?;
        ensure!(
            current.revision == expected,
            "风扇曲线配置已变化，请重新打开编辑"
        );
        let next = changes.merge(current.saved);
        next.validate(&profile)?;
        let bytes = serde_json::to_vec_pretty(&next)?;
        fs::create_dir_all(self.0.parent().context("自定义风扇配置目录不可用")?)
            .context("无法创建自定义风扇配置目录")?;
        crate::storage::write(&self.0, &bytes).context("无法保存本地自定义风扇配置")
    }

    pub(crate) fn select_mode(&self, hal: &Hal, mode: u8) -> Result<u8> {
        self.select(hal, mode, None)
    }

    pub(crate) fn select_manual_mode(&self, hal: &Hal, request: &ModeRequest) -> Result<u8> {
        ensure!(
            request.custom_revision.is_some() == (request.mode == FAN_MODE_CUSTOM),
            "自定义档位必须绑定所见曲线版本，其他档位仅绑定控制来源"
        );
        self.select(hal, request.mode, Some(request))
    }

    fn select(&self, hal: &Hal, mode: u8, expected: Option<&ModeRequest>) -> Result<u8> {
        let power_mode = current_preset(hal)?;
        let profile = if mode == FAN_MODE_CUSTOM {
            super::read_profile(hal)?
        } else {
            super::read_firmware_profile(hal)?
        };
        if let Some(request) = expected {
            ensure!(
                mode_revision(&profile, power_mode) == request.expected_revision,
                "风扇控制来源已变化，请重新选择档位"
            );
        }
        if mode != FAN_MODE_CUSTOM {
            return super::set_mode_from(hal, mode, power_mode, &profile);
        }
        let custom = self.configuration(&profile, Some(power_mode))?;
        if let Some(request) = expected {
            ensure!(
                request.custom_revision.as_deref() == Some(&custom.revision),
                "风扇曲线配置已变化，请重新选择自定义档位"
            );
        }
        let active = profile.current_mode == mode;
        if active && !custom.pending {
            return Ok(mode);
        }
        let Some(saved) = custom.saved else {
            return super::set_mode_from(hal, mode, power_mode, &profile);
        };
        saved.validate(&profile)?;
        match saved {
            Curves::TwoPoint { curves } => {
                let [cpu, gpu1, gpu2] = points(&curves);
                if !active {
                    super::apply_curve(hal, cpu, gpu1, gpu2)?;
                } else {
                    super::edit_curve(hal, [cpu, gpu1, gpu2])?;
                }
            }
            Curves::RpmTable { curves } => {
                if active {
                    rpm::edit(hal, &curves)?;
                } else {
                    rpm::apply(hal, &curves)?;
                }
            }
        }
        Ok(mode)
    }
}

fn points(values: &BTreeMap<String, CurvePoints>) -> [Option<OemCurvePoints>; 3] {
    TWO_POINT_FANS.map(|id| values.get(id).copied().map(Into::into))
}

impl Curves {
    fn is_empty(&self) -> bool {
        match self {
            Self::TwoPoint { curves } => curves.is_empty(),
            Self::RpmTable { curves } => curves.is_empty(),
        }
    }

    fn merge(self, previous: Option<Self>) -> Self {
        match (self, previous) {
            (Self::TwoPoint { curves }, Some(Self::TwoPoint { curves: mut saved })) => {
                saved.extend(curves);
                Self::TwoPoint { curves: saved }
            }
            (Self::RpmTable { curves }, Some(Self::RpmTable { curves: mut saved })) => {
                saved.extend(curves);
                Self::RpmTable { curves: saved }
            }
            (changes, _) => changes,
        }
    }

    fn validate(&self, firmware: &FanProfile) -> Result<()> {
        ensure!(firmware.custom_supported, "固件未声明支持自定义风扇表");
        ensure!(!self.is_empty(), "自定义风扇配置没有曲线");
        match (self, firmware.curve_kind) {
            (Self::TwoPoint { curves }, CurveKind::TwoPoint) => {
                ensure!(
                    curves
                        .keys()
                        .all(|id| TWO_POINT_FANS.contains(&id.as_str())),
                    "自定义配置包含未知风扇"
                );
                profile::prepare(firmware, points(curves)).map(|_| ())
            }
            (Self::RpmTable { curves }, CurveKind::RpmTable) => {
                for (id, curve) in curves.iter() {
                    curve.validate_edit().map_err(|error| anyhow::anyhow!("{id}：{error}"))?;
                    ensure!(
                        firmware.rpm_fans.iter().any(|fan| &fan.id == id && fan.curve.maximum_rpm == curve.maximum_rpm),
                        "{id} 通道或最大转速已变化，请重新编辑"
                    );
                }
                Ok(())
            }
            _ => anyhow::bail!("自定义配置与当前固件曲线类型不符，请重新编辑"),
        }
    }

    fn differs_from(&self, firmware: &FanProfile) -> bool {
        match (self, firmware.curve_kind) {
            (Self::TwoPoint { curves }, CurveKind::TwoPoint) => {
                curves.iter().any(|(id, points)| {
                    !firmware
                        .fans
                        .iter()
                        .any(|fan| fan.present && &fan.id == id && !points.differs_from(fan))
                })
            }
            (Self::RpmTable { curves }, CurveKind::RpmTable) => {
                curves.iter().any(|(id, points)| {
                    !firmware
                        .rpm_fans
                        .iter()
                        .any(|fan| &fan.id == id && fan.curve == *points)
                })
            }
            _ => true,
        }
    }
}
