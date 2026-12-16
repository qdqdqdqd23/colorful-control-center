use std::{env, ffi::OsStr, fs, path::PathBuf};

fn prepare_test_loader() {
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("缺少 Cargo 输出目录"));
    let profile = out
        .ancestors()
        .find(|path| path.file_name() == Some(OsStr::new("build")))
        .and_then(|build| build.parent())
        .expect("无法定位 Tauri 产物目录");
    let source = profile.join("WebView2Loader.dll");
    let destination = profile.join("deps").join("WebView2Loader.dll");
    let loader = fs::read(&source)
        .unwrap_or_else(|error| panic!("读取 Tauri 加载器 {} 失败：{error}", source.display()));
    if fs::read(&destination).as_deref().ok() != Some(loader.as_slice()) {
        fs::create_dir_all(profile.join("deps")).expect("创建测试程序目录失败");
        fs::write(&destination, loader).unwrap_or_else(|error| {
            panic!("部署测试加载器 {} 失败：{error}", destination.display())
        });
    }
    println!("cargo:rerun-if-changed={}", destination.display());
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(control_sim)");
    println!("cargo:rerun-if-env-changed=TAURI_UPDATER_PUBLIC_KEY");
    // 默认资源只链接 bin；清单单独链接所有目标，lib 测试同样依赖 comctl32 v6。
    let windows = tauri_build::WindowsAttributes::new_without_app_manifest();
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("构建 Tauri 资源失败");
    prepare_test_loader();
    println!("cargo:rerun-if-changed=windows.rc");
    println!("cargo:rerun-if-changed=windows.manifest.xml");
    embed_resource::compile_for_everything("windows.rc", embed_resource::NONE)
        .manifest_required()
        .expect("编译 Windows 清单失败");
}
