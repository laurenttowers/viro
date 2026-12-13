#[path = "src/mark.rs"]
#[expect(dead_code, reason = "the build script only rasterizes the icon")]
mod mark;
use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=src/mark.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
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
    let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
        .join("Windows Kits/10/bin");
    let rc = fs::read_dir(sdk)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
        .unwrap_or_else(|| "rc.exe".into());
    assert!(Command::new(rc)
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
