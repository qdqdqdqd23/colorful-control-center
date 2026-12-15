use super::{ProfileGroup, ProfileMeta, authorization, migration, profile_path};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    fs, mem,
    path::{Path, PathBuf},
};

const MAX_CACHED_PROFILES: usize = 256;
const MAX_CACHED_BYTES: usize = 4 * 1024 * 1024;

#[derive(serde::Serialize)]
pub(crate) struct ProfileCatalog {
    pub(crate) profiles: Vec<ProfileMeta>,
    rejected: Vec<String>,
}

struct CachedProfile {
    bytes: Vec<u8>,
    meta: Option<ProfileMeta>,
}

#[derive(Default)]
pub(super) struct Listing {
    profiles: HashMap<PathBuf, CachedProfile>,
}

impl Listing {
    pub(super) fn remove(&mut self, path: &Path) {
        self.profiles.remove(path);
    }

    pub(super) fn read(&mut self, dir: &Path) -> Result<ProfileCatalog> {
        let mut previous = mem::take(&mut self.profiles);
        let mut files = Vec::new();
        let mut rejected = Vec::new();
        let mut cached_bytes = 0;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let bytes = fs::read(&path).with_context(|| format!("读取 {} 失败", path.display()))?;
            // 外部改写可能保留文件大小和修改时间，复用时必须逐字节相等。
            let profile = match previous.remove(&path) {
                Some(cached) if cached.bytes == bytes => cached,
                _ => CachedProfile {
                    meta: read_metadata(dir, &path, &bytes)?,
                    bytes,
                },
            };
            if profile.meta.is_none() {
                rejected.push(entry.file_name().to_string_lossy().into_owned());
            }
            let size = profile.bytes.capacity();
            if self.profiles.len() < MAX_CACHED_PROFILES && size <= MAX_CACHED_BYTES - cached_bytes
            {
                cached_bytes += size;
                files.extend(profile.meta.clone());
                self.profiles.insert(path, profile);
            } else {
                files.extend(profile.meta);
            }
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        rejected.sort();
        Ok(ProfileCatalog { profiles: files, rejected })
    }
}

fn read_metadata(dir: &Path, path: &Path, bytes: &[u8]) -> Result<Option<ProfileMeta>> {
    serde_json::from_slice::<serde::de::IgnoredAny>(bytes)
        .with_context(|| format!("档案 {} 损坏", path.display()))?;
    let source = match migration::decode(bytes) {
        Err(error) => {
            log::warn!("[profiles] 拒绝不符合当前格式的档案 {}：{error:#}", path.display());
            return Ok(None);
        }
        Ok(source) => source,
    };
    if profile_path(dir, &source.file.name)? != path {
        log::warn!("[profiles] 拒绝档案名与文件名不一致的档案 {}", path.display());
        return Ok(None);
    }
    source.report_legacy_targets();
    let legacy_binding_digest = source.legacy_binding_digest().map(str::to_owned);
    let file = source.file;
    let revision = authorization::digest(&file)?;
    Ok(Some(ProfileMeta {
        groups: ProfileGroup::captured(&file.settings),
        name: file.name,
        revision,
        legacy_binding_digest,
    }))
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
