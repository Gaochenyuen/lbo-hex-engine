//! 生成原生 starter。
//!
//! 构建时 `build.rs` 把 `starter_stub.rs` 编译成极小的原生模板，并嵌入 lbo。
//! 不调用编译器。
//!
//! - Linux：`starter`（ELF），在二进制内嵌 lbo 路径；
//! - Windows：`starter.exe`（GUI 子系统，无控制台），同样内嵌路径；
//! - macOS：`starter.app`，路径写入 `Contents/Resources/lbo.path`。
//!   Mach-O 二进制保持模板原样，避免改写已签名的代码页导致签名失效。

use std::path::{Path, PathBuf};

#[cfg(not(target_os = "macos"))]
const MAGIC: &[u8] = b"LBO-STARTER-PATH-V1";
#[cfg(not(target_os = "macos"))]
const SLOT_LEN: usize = 4096;

#[cfg(target_os = "windows")]
const TEMPLATE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/starter-template.exe"));
#[cfg(not(target_os = "windows"))]
const TEMPLATE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/starter-template"));

pub fn name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "starter"
    }
    #[cfg(target_os = "macos")]
    {
        "starter.app"
    }
    #[cfg(target_os = "windows")]
    {
        "starter.exe"
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        "starter"
    }
}

/// 在 `out_dir` 写 starter；返回实际路径。
pub fn generate(out_dir: &Path) -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("无法定位 lbo：{e}"))?
        .canonicalize()
        .map_err(|e| format!("无法解析 lbo 路径：{e}"))?;
    let lbo = exe.to_string_lossy();
    if lbo.contains(['\n', '\r']) {
        return Err("lbo 路径包含换行，无法写入 starter".into());
    }
    // macOS 上不能改写 Mach-O：ld64 会写入 ad-hoc 代码签名，任何代码页修改都会
    // 让签名失效。路径改用应用包内的文本 sidecar，模板二进制原样复制。
    #[cfg(target_os = "macos")]
    let template: &[u8] = TEMPLATE;
    #[cfg(not(target_os = "macos"))]
    let template = patch(TEMPLATE, &lbo)?;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("创建目录失败：{e}"))?;

    #[cfg(target_os = "macos")]
    {
        let app = out_dir.join(name());
        if app.exists() {
            std::fs::remove_dir_all(&app).map_err(|e| format!("清理旧 starter.app 失败：{e}"))?;
        }
        let macos = app.join("Contents/MacOS");
        let resources = app.join("Contents/Resources");
        std::fs::create_dir_all(&macos).map_err(|e| format!("创建 starter.app 失败：{e}"))?;
        std::fs::create_dir_all(&resources).map_err(|e| format!("创建 starter.app 失败：{e}"))?;
        let binary = macos.join("starter");
        std::fs::write(&binary, template).map_err(|e| format!("写入 starter 失败：{e}"))?;
        set_executable(&binary)?;
        // 与可执行文件分离，写入路径不会改变 Mach-O 代码页或已有签名。
        std::fs::write(resources.join("lbo.path"), lbo.as_bytes())
            .map_err(|e| format!("写入 lbo.path 失败：{e}"))?;
        let plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                     <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
                     \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                     <plist version=\"1.0\"><dict>\n\
                     <key>CFBundleName</key><string>starter</string>\n\
                     <key>CFBundleDisplayName</key><string>starter</string>\n\
                     <key>CFBundleIdentifier</key><string>org.hexfield.starter</string>\n\
                     <key>CFBundleVersion</key><string>1</string>\n\
                     <key>CFBundlePackageType</key><string>APPL</string>\n\
                     <key>CFBundleExecutable</key><string>starter</string>\n\
                     <key>LSMinimumSystemVersion</key><string>10.13</string>\n\
                     <key>NSHighResolutionCapable</key><true/>\n\
                     </dict></plist>\n";
        std::fs::write(app.join("Contents/Info.plist"), plist)
            .map_err(|e| format!("写入 Info.plist 失败：{e}"))?;
        Ok(app)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let path = out_dir.join(name());
        std::fs::write(&path, template).map_err(|e| format!("写入 starter 失败：{e}"))?;
        #[cfg(unix)]
        set_executable(&path)?;
        Ok(path)
    }
}

#[cfg(not(target_os = "macos"))]
fn patch(template: &[u8], lbo: &str) -> Result<Vec<u8>, String> {
    let position = template
        .windows(MAGIC.len())
        .position(|window| window == MAGIC)
        .ok_or_else(|| "starter 模板缺少路径占位符".to_string())?;
    let path = lbo.as_bytes();
    if path.len() + 1 > SLOT_LEN - MAGIC.len() {
        return Err("lbo 路径太长，无法写入 starter".into());
    }
    let mut bytes = template.to_vec();
    let slot = &mut bytes[position..position + SLOT_LEN];
    slot[MAGIC.len()..].fill(0);
    slot[MAGIC.len()..MAGIC.len() + path.len()].copy_from_slice(path);
    Ok(bytes)
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置权限失败：{e}"))
}
