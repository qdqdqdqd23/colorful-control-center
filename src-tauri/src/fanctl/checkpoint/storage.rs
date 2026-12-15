use super::{FanCheckpoint, Patch};
use anyhow::{Result, anyhow, bail};
use ccc_core::{fan::OemCurveTable, rpm::Pair};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StoredCheckpoint {
    #[serde(deserialize_with = "Option::deserialize")]
    curve_table: Option<OemCurveTable>,
    #[serde(deserialize_with = "Option::deserialize")]
    rpm_pairs: Option<Vec<StoredPair>>,
    fields: Vec<StoredPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    option_writes_mode: Option<bool>,
    mode: u8,
    #[serde(deserialize_with = "Option::deserialize")]
    offset_raw: Option<u8>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPair {
    query: u8,
    tables: [Vec<u8>; 2],
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPatch {
    offset: usize,
    data: Vec<u8>,
}

impl FanCheckpoint {
    pub(crate) fn stored(&self) -> StoredCheckpoint {
        StoredCheckpoint {
            curve_table: self.table,
            rpm_pairs: self.rpm_pairs.as_ref().map(|pairs| {
                pairs
                    .iter()
                    .map(|pair| StoredPair {
                        query: pair.query,
                        tables: [pair.tables[0].to_vec(), pair.tables[1].to_vec()],
                    })
                    .collect()
            }),
            fields: self
                .fields
                .iter()
                .map(|patch| StoredPatch {
                    offset: patch.offset,
                    data: patch.data.clone(),
                })
                .collect(),
            mode: self.mode,
            option_writes_mode: self.option_writes_mode,
            offset_raw: self.offset_raw,
        }
    }
}
impl StoredCheckpoint {
    pub(crate) fn covers_preset(&self) -> bool {
        self.option_writes_mode.is_none()
    }

    pub(crate) fn restore(&self) -> Result<FanCheckpoint> {
        super::super::validate_mode(self.mode)?;
        if self.curve_table.is_some() && self.rpm_pairs.is_some() {
            bail!("风扇恢复记录无效");
        }
        if self
            .curve_table
            .is_some_and(|rows| rows.iter().all(Option::is_none))
        {
            bail!("风扇恢复表不包含有效通道");
        }
        let rpm_pairs = self
            .rpm_pairs
            .as_ref()
            .map(|pairs| parse_pairs(pairs))
            .transpose()?;
        let fields = parse_fields(&self.fields, self.option_writes_mode)?;
        Ok(FanCheckpoint {
            table: self.curve_table,
            rpm_pairs,
            fields,
            option_writes_mode: self.option_writes_mode,
            mode: self.mode,
            offset_raw: self.offset_raw,
        })
    }
}
fn parse_pairs(pairs: &[StoredPair]) -> Result<Vec<Pair>> {
    if !(1..=2).contains(&pairs.len()) {
        bail!("风扇恢复表数量无效");
    }
    let mut seen = BTreeSet::new();
    pairs
        .iter()
        .map(|pair| {
            if ![40, 42].contains(&pair.query) || !seen.insert(pair.query) {
                bail!("风扇恢复表标识无效");
            }
            Ok(Pair {
                query: pair.query,
                tables: [
                    pair.tables[0]
                        .as_slice()
                        .try_into()
                        .map_err(|_| anyhow!("风扇恢复表长度无效"))?,
                    pair.tables[1]
                        .as_slice()
                        .try_into()
                        .map_err(|_| anyhow!("风扇恢复表长度无效"))?,
                ],
            })
        })
        .collect()
}
fn parse_fields(fields: &[StoredPatch], option_writes_mode: Option<bool>) -> Result<Vec<Patch>> {
    let quiet = super::saved::ENTERTAINMENT_QUIET_OFFSET;
    let mut allowed = vec![(5, 1)];
    match option_writes_mode {
        Some(false) => (),
        Some(true) => {
            allowed.push((quiet, 1));
            allowed.extend((70..74).map(|slot| (slot, 1)));
        }
        None => {
            allowed.extend([(7, 1), (quiet, 1), (70, 8)]);
            for index in 0..3 {
                let (duty, temp, slope) = ccc_core::fan::oem_page4_offsets(index);
                allowed.extend([(duty, 4), (temp, 4), (slope, 6)]);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for field in fields {
        if !allowed.contains(&(field.offset, field.data.len()))
            || !seen.insert(field.offset)
            || field.offset == quiet && field.data[0] > 1
        {
            bail!("风扇恢复字段范围或顺序无效");
        }
        result.push(Patch::new(field.offset, field.data.clone()));
    }
    if !seen.contains(&5) || option_writes_mode.is_none() && !seen.contains(&7) {
        bail!("风扇恢复字段不完整");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn checkpoint() -> FanCheckpoint {
        FanCheckpoint {
            option_writes_mode: None,
            table: Some([Some([7; 14]), None, None]),
            rpm_pairs: None,
            fields: vec![
                Patch::new(16, [1, 2, 3, 4]),
                Patch::new(5, [0]),
                Patch::new(7, [10]),
            ],
            mode: 0,
            offset_raw: Some(26),
        }
    }
    #[test]
    fn strict_round_trip_preserves_curve_table_and_fields() {
        let original = checkpoint();
        let bytes = serde_json::to_vec(&original.stored()).unwrap();
        let saved: StoredCheckpoint = serde_json::from_slice(&bytes).unwrap();
        assert!(saved.restore().unwrap() == original);
    }
    #[test]
    fn option_snapshot_keeps_only_owned_slots_when_promoted_to_full_preset() {
        let mut first = checkpoint();
        first.option_writes_mode = Some(true);
        first.fields = vec![Patch::new(5, [6]), Patch::new(72, [6]), Patch::new(9, [1])];
        let mut next = checkpoint();
        next.fields
            .push(Patch::new(70, [0, 5, 0, 8, 10, 20, 30, 40]));
        assert!(first.stored().restore().unwrap() == first);
        assert!(!first.stored().covers_preset());
        let mut invalid = first.stored();
        invalid.fields.push(StoredPatch {
            offset: 76,
            data: vec![33],
        });
        assert!(invalid.restore().is_err());

        first.remember_missing(&next);
        assert!(first.stored().covers_preset());
        assert!(first.stored().restore().unwrap() == first);
        assert!(
            first
                .fields
                .contains(&Patch::new(70, [0, 5, 6, 8, 10, 20, 30, 40]))
        );
        assert_eq!(first.entertainment_quiet(), Some(true));
    }
    #[test]
    fn rejects_unknown_fields_invalid_offsets_lengths_and_duplicate_slots() {
        let mut saved = checkpoint().stored();
        saved.fields[0].offset = 200;
        assert!(saved.restore().is_err());
        saved = checkpoint().stored();
        saved.fields.push(saved.fields[1].clone());
        assert!(saved.restore().is_err());
        saved = checkpoint().stored();
        saved.curve_table = Some([None; 3]);
        assert!(saved.restore().is_err());
        saved = checkpoint().stored();
        saved.rpm_pairs = Some(vec![]);
        assert!(saved.restore().is_err());
        let mut json = serde_json::to_value(checkpoint().stored()).unwrap();
        json["unknown"] = true.into();
        assert!(serde_json::from_value::<StoredCheckpoint>(json).is_err());
        let mut json = serde_json::to_value(checkpoint().stored()).unwrap();
        json.as_object_mut().unwrap().remove("offsetRaw");
        json["offset"] = 10.into();
        assert!(serde_json::from_value::<StoredCheckpoint>(json).is_err());
        let mut json = serde_json::to_value(checkpoint().stored()).unwrap();
        json.as_object_mut().unwrap().remove("curveTable");
        json["package"] = serde_json::json!(vec![0; 256]);
        assert!(serde_json::from_value::<StoredCheckpoint>(json).is_err());
    }
}
