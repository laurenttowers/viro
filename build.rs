#[path = "src/mark.rs"]
#[expect(dead_code, reason = "the build script only rasterizes the icon")]
mod mark;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn rustc_version() -> String {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    Command::new(rustc)
        .arg("-vV")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().replace("\r\n", "\n"))
        .unwrap_or_else(|| "unknown".into())
}

fn detect_sdk_version(rc: &Path) -> String {
    // Expected Windows Kits layout: .../Windows Kits/10/bin/<sdk-version>/x64/rc.exe
    rc.parent()
        .and_then(|arch| arch.parent())
        .and_then(|ver| ver.file_name())
        .and_then(|s| s.to_str())
        .filter(|s| s.starts_with("10."))
        .unwrap_or("unknown")
        .to_owned()
}

fn record_build_inputs(out: &Path, sdk_version: &str, rc_path: Option<&Path>) {
    let target = env::var("TARGET").unwrap_or_else(|_| "unknown".into());
    let profile = env::var("PROFILE").unwrap_or_else(|_| "unknown".into());
    let rustc = rustc_version();
    let rc_str = rc_path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "none".into());
    let manifest = format!(
        "{{\n  \"package_version\": {},\n  \"target\": {},\n  \"profile\": {},\n  \"rustc\": {},\n  \"windows_sdk\": {},\n  \"rc_exe\": {}\n}}\n",
        json_escape(env!("CARGO_PKG_VERSION")),
        json_escape(&target),
        json_escape(&profile),
        json_escape(&rustc),
        json_escape(sdk_version),
        json_escape(&rc_str),
    );
    fs::write(out.join("build-inputs.json"), &manifest).unwrap();
    if let Some(dest) = env::var_os("VIRO_BUILD_MANIFEST_PATH") {
        let dest = PathBuf::from(dest);
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).unwrap();
            }
        }
        fs::write(&dest, &manifest).unwrap();
    }
    println!("cargo:rustc-env=VIRO_BUILD_TARGET={target}");
    println!("cargo:rustc-env=VIRO_WINDOWS_SDK={sdk_version}");
}

fn resolve_rc() -> PathBuf {
    if let Some(explicit) = env::var_os("VIRO_RC_EXE") {
        let path = PathBuf::from(explicit);
        assert!(
            path.is_file(),
            "VIRO_RC_EXE does not point to an existing rc.exe: {}",
            path.display()
        );
        return path;
    }
    let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
        .join("Windows Kits/10/bin");
    if let Ok(pinned) = env::var("VIRO_WINDOWS_SDK_VERSION") {
        let pinned = pinned.trim();
        if !pinned.is_empty() {
            let candidate = sdk.join(pinned).join("x64/rc.exe");
            assert!(
                candidate.is_file(),
                "Pinned Windows SDK {pinned} rc.exe not found at {}",
                candidate.display()
            );
            return candidate;
        }
    }
    fs::read_dir(sdk)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
        .unwrap_or_else(|| "rc.exe".into())
}

fn bundle_ort(out: &Path) {
    use sha2::{Digest, Sha256};
    println!("cargo:rustc-check-cfg=cfg(bundled_ort)");
    println!("cargo:rerun-if-env-changed=VIRO_ORT_DIR");
    let Some(dir) = env::var_os("VIRO_ORT_DIR") else {
        return;
    };
    assert_eq!(env::var("TARGET").unwrap(), "x86_64-pc-windows-msvc");
    for (name, digest) in [
        (
            "onnxruntime.dll",
            "348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042",
        ),
        (
            "LICENSE",
            "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674",
        ),
        (
            "ThirdPartyNotices.txt",
            "bf8073fd6a112ac2a656bb60799652127e881689e51d37ad20df446cd5188b2d",
        ),
    ] {
        let path = Path::new(&dir).join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path).expect("Run scripts/prepare-ort.ps1 first");
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            digest,
            "Unverified {name}"
        );
        fs::write(out.join(name), bytes).unwrap();
    }
    println!("cargo:rustc-cfg=bundled_ort");
}

fn main() {
    println!("cargo:rerun-if-changed=src/mark.rs");
    println!("cargo:rerun-if-changed=rust-toolchain.toml");
    println!("cargo:rerun-if-env-changed=VIRO_WINDOWS_SDK_VERSION");
    println!("cargo:rerun-if-env-changed=VIRO_RC_EXE");
    println!("cargo:rerun-if-env-changed=VIRO_BUILD_MANIFEST_PATH");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    bundle_ort(&out);
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        record_build_inputs(&out, "none", None);
        return;
    }
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for n in sizes {
        let offset = 6 + 16 * sizes.len() + images.len();
        let mask = n.div_ceil(32) * 4 * n;
        let len = n * n * 4;
        ico.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((40 + len + mask).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        for field in [40, n, 2 * n, 0x00200001, 0, len, 0, 0, 0, 0] {
            images.extend(field.to_le_bytes())
        }
        for row in mark::pixels(n).chunks_exact(4 * n as usize).rev() {
            for p in row.as_chunks::<4>().0 {
                images.extend([p[2], p[1], p[0], p[3]])
            }
        }
        images.resize(images.len() + mask as usize, 0);
    }
    ico.extend(images);
    fs::write(out.join("viro.ico"), ico).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let fields = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .join(",");
    let resources = format!(
        r#"1 ICON "viro.ico"
1 VERSIONINFO
FILEVERSION {fields}
PRODUCTVERSION {fields}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Viro\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "ProductName", "Viro\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    fs::write(out.join("viro.rc"), resources).unwrap();
    let rc = resolve_rc();
    let sdk_version = detect_sdk_version(&rc);
    record_build_inputs(&out, &sdk_version, Some(&rc));
    assert!(Command::new(&rc)
        .current_dir(&out)
        .args(["/nologo", "viro.rc"])
        .status()
        .expect("Windows SDK resource compiler")
        .success());
    println!(
        "cargo:rustc-link-arg-bin=viro={}",
        out.join("viro.res").display()
    );
}
