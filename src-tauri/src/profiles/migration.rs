use super::{ProfileFile, ProfileSettings, validate, validate_file_header};
use crate::lighting::{Rgb, options};
use anyhow::Result;
use serde::de::{
    Deserialize, DeserializeSeed, Deserializer, Error, IntoDeserializer, MapAccess, Visitor,
    value::MapAccessDeserializer,
};
use sha2::{Digest, Sha256};
use std::{fmt, marker::PhantomData};

pub(super) struct DecodedProfile {
    pub(super) file: ProfileFile,
    removed_light_bar: bool,
    legacy_binding_digest: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LegacyField {
    #[default]
    Absent,
    Empty,
    Target,
}

impl LegacyField {
    fn read<'de, V: Deserialize<'de>, M: MapAccess<'de>>(
        &mut self,
        map: &mut M,
        key: &'static str,
    ) -> Result<Option<V>, M::Error> {
        if *self != Self::Absent {
            return Err(M::Error::duplicate_field(key));
        }
        let value: Option<JsonObject<V>> = map.next_value()?;
        *self = if value.is_some() {
            Self::Target
        } else {
            Self::Empty
        };
        Ok(value.map(|value| value.0))
    }
}

impl DecodedProfile {
    pub(super) fn legacy_binding_digest(&self) -> Option<&str> {
        self.legacy_binding_digest.as_deref()
    }

    pub(super) fn report_legacy_targets(&self) {
        if self.removed_light_bar {
            log::info!(
                "[profiles] 读取旧档案时跳过已移除的普通灯条目标：{}",
                self.file.name
            );
        }
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<DecodedProfile> {
    let source: ProfileFile<ImportedSettings> = serde_json::from_slice(bytes)?;
    let decoded = DecodedProfile {
        file: ProfileFile {
            version: source.version,
            name: source.name,
            saved_at_ms: source.saved_at_ms,
            settings: source.settings.current,
        },
        removed_light_bar: source.settings.legacy_light_bar == LegacyField::Target,
        legacy_binding_digest: (source.settings.legacy_light_bar == LegacyField::Empty)
            .then(|| legacy_file_digest(bytes)),
    };
    validate_file_header(&decoded.file)?;
    validate(&decoded.file.settings)?;
    Ok(decoded)
}

fn legacy_file_digest(bytes: &[u8]) -> String {
    // 旧版以紧凑 JSON 计算摘要，落盘用了缩进。只跳过已校验文件中字符串外的空白。
    let mut hash = Sha256::new();
    let mut quoted = false;
    let mut escaped = false;
    let mut start = 0;
    for (index, byte) in bytes.iter().copied().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b' ' | b'\t' | b'\r' | b'\n' if !quoted => {
                if start < index {
                    hash.update(&bytes[start..index]);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    hash.update(&bytes[start..]);
    format!("{:x}", hash.finalize())
}

struct ImportedSettings {
    current: ProfileSettings,
    legacy_light_bar: LegacyField,
}

impl<'de> Deserialize<'de> for ImportedSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReadSettings;
        impl<'de> Visitor<'de> for ReadSettings {
            type Value = ImportedSettings;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("档案设置对象")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                let mut fields = SettingsFields {
                    map,
                    lighting_options: None,
                };
                let mut current =
                    ProfileSettings::deserialize(MapAccessDeserializer::new(&mut fields))?;
                let mut legacy_light_bar = LegacyField::Absent;
                if let Some(options) = fields.lighting_options.flatten() {
                    legacy_light_bar = options.values.legacy_light_bar;
                    current.lighting_options = Some(options::Target {
                        keyboard_type: options.keyboard_type,
                        values: options.values.current,
                    });
                }
                Ok(ImportedSettings {
                    current,
                    legacy_light_bar,
                })
            }
        }
        deserializer.deserialize_map(ReadSettings)
    }
}

// 文件读取处理旧键，当前设置仍按各自的类型解码。
struct SettingsFields<M> {
    map: M,
    lighting_options: Option<Option<ImportedLightingOptions>>,
}

impl<'de, M: MapAccess<'de>> MapAccess<'de> for SettingsFields<M> {
    type Error = M::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        while let Some(key) = self.map.next_key::<String>()? {
            if key != "lightingOptions" {
                return seed.deserialize(key.into_deserializer()).map(Some);
            }
            if self.lighting_options.is_some() {
                return Err(M::Error::duplicate_field("lightingOptions"));
            }
            let options: Option<JsonObject<ImportedLightingOptions>> = self.map.next_value()?;
            self.lighting_options = Some(options.map(|options| options.0));
        }
        Ok(None)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        self.map.next_value_seed(seed)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImportedLightingOptions {
    keyboard_type: u8,
    values: ImportedLightingValues,
}

struct ImportedLightingValues {
    current: options::Values,
    legacy_light_bar: LegacyField,
}

impl<'de> Deserialize<'de> for ImportedLightingValues {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReadLighting;
        impl<'de> Visitor<'de> for ReadLighting {
            type Value = ImportedLightingValues;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("灯光策略设置对象")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                let mut fields = LightingFields {
                    map,
                    legacy_light_bar: LegacyField::Absent,
                };
                let current =
                    options::Values::deserialize(MapAccessDeserializer::new(&mut fields))?;
                Ok(ImportedLightingValues {
                    current,
                    legacy_light_bar: fields.legacy_light_bar,
                })
            }
        }
        deserializer.deserialize_map(ReadLighting)
    }
}

struct LightingFields<M> {
    map: M,
    legacy_light_bar: LegacyField,
}

impl<'de, M: MapAccess<'de>> MapAccess<'de> for LightingFields<M> {
    type Error = M::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        while let Some(key) = self.map.next_key::<String>()? {
            if key != "lightBar" {
                return seed.deserialize(key.into_deserializer()).map(Some);
            }
            let _ = self
                .legacy_light_bar
                .read::<RetiredLightBar, _>(&mut self.map, "lightBar")?;
        }
        Ok(None)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        self.map.next_value_seed(seed)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RetiredLightBar {
    #[serde(rename = "enabled")]
    _enabled: bool,
    #[serde(rename = "color")]
    _color: JsonObject<Rgb>,
}

struct JsonObject<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for JsonObject<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReadObject<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for ReadObject<T> {
            type Value = JsonObject<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("JSON 对象")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(JsonObject)
            }
        }
        deserializer.deserialize_map(ReadObject(PhantomData))
    }
}
