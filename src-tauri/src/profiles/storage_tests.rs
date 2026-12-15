use super::*;
use sha2::{Digest, Sha256};
use std::{fs, fs::OpenOptions, os::windows::fs::OpenOptionsExt};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

fn settings(mode: u8) -> ProfileSettings {
    ProfileSettings {
        fan_mode: Some(mode),
        ..Default::default()
    }
}

const LEGACY_LIGHT_BAR: &str = r#"{"enabled":false,"color":{"r":12,"g":34,"b":56}}"#;

fn old_binding(file: &ProfileFile, compact: &str) -> authorization::Binding {
    authorization::Binding {
        profile: file.name.clone(),
        digest: format!("{:x}", Sha256::digest(compact.as_bytes())),
        mode: None,
    }
}

fn test_file(name: &str, settings: ProfileSettings) -> ProfileFile {
    ProfileFile {
        version: 1,
        name: name.into(),
        saved_at_ms: 1,
        settings,
    }
}

fn lighting_file() -> ProfileFile {
    let settings = serde_json::from_str(
        r#"{
        "lightingOptions": {"keyboardType":2,"values": {
            "idleTimer":{"enabled":true,"seconds":65},"bootOverride":true,
            "logo":{"enabled":false,"color":{"r":1,"g":2,"b":3}},"topCover":null
        }},
        "lightBar":{"kind":"x58","settings":{"brightness":1,"speed":3,"effect":"scan","colorId":6}}
    }"#,
    )
    .unwrap();
    test_file("普通灯条旧档案", settings)
}

fn with_legacy_light_bar(json: &str, target: &str) -> String {
    json.replacen(
        "\"topCover\":",
        &format!("\"lightBar\":{target},\"topCover\":"),
        1,
    )
}

#[test]
fn ordinary_light_bar_migration_preserves_current_values_and_uses_current_revision_to_save() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let file = lighting_file();
    let path = profile_path(dir, &file.name).unwrap();
    let current = serde_json::to_string(&file).unwrap();
    let source = with_legacy_light_bar(&current, LEGACY_LIGHT_BAR);
    fs::write(&path, &source).unwrap();

    assert!(import(&source).unwrap() == file);
    assert!(load_from(dir, &file.name).unwrap() == file);
    assert!(serde_json::from_str::<ProfileFile>(&source).is_err());
    let saved_settings =
        serde_json::from_str::<serde_json::Value>(&source).unwrap()["settings"].clone();
    assert!(serde_json::from_value::<ProfileSettings>(saved_settings).is_err());
    let meta = list_in(dir).unwrap().remove(0);
    assert_eq!(meta.groups, [ProfileGroup::Lighting]);
    assert_eq!(meta.revision, authorization::digest(&file).unwrap());
    assert!(meta.legacy_binding_digest.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), source);

    save_in(dir, file.settings.clone(), &file.name, Some(&meta.revision)).unwrap();
    let output = fs::read_to_string(path).unwrap();
    assert!(
        serde_json::from_str::<ProfileFile>(&output)
            .unwrap()
            .settings
            == file.settings
    );
    let json: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(
        json["settings"]["lightingOptions"]["values"]
            .get("lightBar")
            .is_none()
    );
    assert_eq!(json["settings"]["lightBar"]["kind"], "x58");
}

#[test]
fn ordinary_light_bar_legacy_binding_requires_an_empty_retired_target() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let mut file = lighting_file();
    file.settings.light_bar = None;
    let path = profile_path(dir, &file.name).unwrap();
    let current_binding = authorization::Binding::reviewed(&file, None).unwrap();
    for (bar, eligible) in [("null", true), (LEGACY_LIGHT_BAR, false)] {
        let current = serde_json::to_string(&file).unwrap();
        let source = with_legacy_light_bar(&current, bar);
        let old = old_binding(&file, &source);
        fs::write(&path, &source).unwrap();
        assert!(import(&source).unwrap() == file);
        assert!(current_binding.load(dir).unwrap() == file);
        assert_eq!(old.load(dir).is_ok(), eligible);
        assert_eq!(
            list_in(dir).unwrap()[0].legacy_binding_digest.as_deref(),
            eligible.then_some(old.digest.as_str())
        );
        assert!(check_revision(&path, &file.name, Some(&old.digest)).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }

    let source = with_legacy_light_bar(&serde_json::to_string(&file).unwrap(), "null");
    let old = old_binding(&file, &source);
    let pretty = with_legacy_light_bar(&serde_json::to_string_pretty(&file).unwrap(), "null");
    fs::write(&path, &pretty).unwrap();
    assert!(old.load(dir).unwrap() == file);
    fs::write(
        &path,
        pretty.replacen("\"seconds\": 65", "\"seconds\": 66", 1),
    )
    .unwrap();
    assert!(old.load(dir).is_err());
    assert!(current_binding.load(dir).is_err());
}

#[test]
fn ordinary_light_bar_migration_rejects_invalid_shapes_unknowns_and_duplicates() {
    let json = serde_json::to_string(&lighting_file()).unwrap();
    for slipped in [
        r#"{"enabled":false,"color":{"r":0,"g":0,"b":256}}"#,
        r#"{"enabled":false,"color":{"r":0,"g":0,"b":0,"shade":0}}"#,
        r#"{"enabled":false,"color":{"r":0,"r":1,"g":0,"b":0}}"#,
        r#"{"enabled":false,"enabled":true,"color":{"r":0,"g":0,"b":0}}"#,
        r#"{"enabled":false,"color":[0,0,0]}"#,
        r#"[false,{"r":0,"g":0,"b":0}]"#,
        r#"null,"lightBar":null"#,
        r#"null,"unknown":null"#,
        r#"null,"idleTimer":{"enabled":true,"seconds":65}"#,
    ] {
        assert!(
            import(&with_legacy_light_bar(&json, slipped)).is_err(),
            "{slipped}"
        );
    }
    let duplicate = json.replacen(
        "\"lightingOptions\":",
        "\"lightingOptions\":null,\"lightingOptions\":",
        1,
    );
    assert!(import(&duplicate).is_err());
    let unknown = json.replacen("\"values\":", "\"unknown\":true,\"values\":", 1);
    assert!(import(&unknown).is_err());
}

#[test]
fn obsolete_fan_fields_never_authorize_or_overwrite_an_existing_file() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let file = test_file("旧档案", settings(0));
    let path = dir.join("旧档案.json");
    let reviewed = authorization::Binding::reviewed(&file, None).unwrap();
    save_in(dir, settings(0), "现有档案", None).unwrap();
    for (key, value) in [
        ("dustSchedule", serde_json::Value::Null),
        ("dustSchedule", serde_json::json!({"weekdays":65,"hour":23,"onResume":true})),
        ("fanSoftwareCurves", serde_json::Value::Null),
        ("fanSoftwareCurves", serde_json::json!({})),
        ("fanRpmCurves", serde_json::json!({"cpu":[{"tempC":35,"rpmPct":30}]})),
    ] {
        let mut source = serde_json::to_value(&file).unwrap();
        source["settings"][key] = value;
        let content = source.to_string();
        fs::write(&path, &content).unwrap();
        assert!(import(&content).is_err());
        assert!(load_from(dir, &file.name).is_err());
        assert!(reviewed.load(dir).is_err());
        let old = old_binding(&file, &content);
        assert!(old.load(dir).is_err());
        for expected in [None, Some(old.digest.as_str())] {
            let error = save_in(dir, settings(1), &file.name, expected).unwrap_err();
            assert!(error.to_string().contains("请使用其他名称"));
        }
        let list = list_in(dir).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "现有档案");
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
    }
}

#[test]
fn file_import_rejects_unknowns_and_duplicate_keys() {
    for settings in [
        r#"{"fanMode":0,"fanMode":1}"#,
        r#"{"fanMode":0,"unknown":true}"#,
        r#"{"keyboard":{"fnLocked":false,"fnLocked":true}}"#,
        r#"{"dustSchedule":null}"#,
    ] {
        let raw = format!(r#"{{"version":1,"name":"Test","savedAtMs":0,"settings":{settings}}}"#);
        assert!(import(&raw).is_err(), "{raw}");
    }
    assert!(import(r#"{"version":1,"name":"Test","name":"Other","savedAtMs":0,"settings":{"fanMode":0}}"#).is_err());
}

#[test]
fn case_only_save_never_overwrites_an_existing_profile_identity() {
    let root = tempfile::tempdir().unwrap();
    save_in(root.path(), settings(0), "Gaming", None).unwrap();
    let before = fs::read(root.path().join("Gaming.json")).unwrap();
    let error = save_in(root.path(), settings(1), "gaming", None).unwrap_err();
    assert!(format!("{error:#}").contains("仅大小写不同"));
    assert_eq!(fs::read(root.path().join("Gaming.json")).unwrap(), before);
    assert_eq!(load_from(root.path(), "Gaming").unwrap().name, "Gaming");
}

#[test]
fn actual_profile_save_load_and_overwrite_keep_current_contract() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("档案");
    save_in(&dir, settings(0), " 均衡 ", None).unwrap();
    assert_eq!(load_from(&dir, "均衡").unwrap().settings.fan_mode, Some(0));
    let first = list_in(&dir).unwrap().remove(0);
    assert!(save_in(&dir, settings(1), "均衡", None).is_err());
    save_in(&dir, settings(1), "均衡", Some(&first.revision)).unwrap();
    assert!(save_in(&dir, settings(0), "均衡", Some(&first.revision)).is_err());
    let saved = load_from(&dir, "均衡").unwrap();
    assert_eq!(saved.settings.fan_mode, Some(1));
    assert_eq!(saved.version, 1);
    let metadata = list_in(&dir).unwrap();
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].groups, [ProfileGroup::Performance]);
    assert_eq!(metadata[0].revision, authorization::digest(&saved).unwrap());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn profile_replace_failure_preserves_previous_file_and_error_cause() {
    let root = tempfile::tempdir().unwrap();
    save_in(root.path(), settings(0), "均衡", None).unwrap();
    let revision = list_in(root.path()).unwrap().remove(0).revision;
    let target = root.path().join("均衡.json");
    let original = fs::read(&target).unwrap();
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&target)
        .unwrap();
    let error = save_in(root.path(), settings(1), "均衡", Some(&revision)).unwrap_err();
    assert!(format!("{error:#}").contains("保存档案失败"));
    assert!(
        error
            .root_cause()
            .downcast_ref::<std::io::Error>()
            .is_some()
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    drop(locked);
    save_in(root.path(), settings(1), "均衡", Some(&revision)).unwrap();
    assert_eq!(
        load_from(root.path(), "均衡").unwrap().settings.fan_mode,
        Some(1)
    );
}

#[test]
fn incomplete_temporary_files_are_ignored_and_corrupt_profiles_are_errors() {
    let root = tempfile::tempdir().unwrap();
    save_in(root.path(), settings(0), "均衡", None).unwrap();
    fs::write(root.path().join(".ccc-uncommitted.tmp"), b"{partial").unwrap();
    assert_eq!(list_in(root.path()).unwrap().len(), 1);
    fs::write(root.path().join("broken.json"), b"{partial").unwrap();
    assert!(
        list_in(root.path())
            .err()
            .unwrap()
            .to_string()
            .contains("损坏")
    );
    assert!(load_from(root.path(), "broken").is_err());
    assert_eq!(
        fs::read(root.path().join("broken.json")).unwrap(),
        b"{partial"
    );
}

#[test]
fn invalid_names_or_settings_never_replace_an_existing_profile() {
    let root = tempfile::tempdir().unwrap();
    save_in(root.path(), settings(0), "均衡", None).unwrap();
    let before = fs::read(root.path().join("均衡.json")).unwrap();
    assert!(save_in(root.path(), settings(0), "COM¹", None).is_err());
    let revision = list_in(root.path()).unwrap().remove(0).revision;
    assert!(
        save_in(
            root.path(),
            ProfileSettings::default(),
            "均衡",
            Some(&revision)
        )
        .is_err()
    );
    assert_eq!(fs::read(root.path().join("均衡.json")).unwrap(), before);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}
