//! The two signed executables each carry their own trusted runtime bytes.
//! Model-free use never creates or loads a private DLL.
use super::*;

#[cfg(not(bundled_ort))]
pub(super) fn locate() -> R<(PathBuf, Option<File>)> {
    let dll =
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows ONNX Runtime unavailable")?)
            .join("System32/onnxruntime.dll");
    if !dll.is_absolute() || !dll.is_file() {
        return Err("Windows ONNX Runtime 1.17+ required".into());
    }
    Ok((dll, None))
}

#[cfg(bundled_ort)]
pub(super) fn locate() -> R<(PathBuf, Option<File>)> {
    use std::os::windows::fs::OpenOptionsExt;
    const DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/onnxruntime.dll"));
    let dir = base()?.join("runtime/ort-1.32.0-x64");
    check(&dir)?;
    let _lock = lock(&dir.join("install.lock"))?;
    for (name, bytes) in [
        (
            "LICENSE",
            include_bytes!(concat!(env!("OUT_DIR"), "/LICENSE")).as_slice(),
        ),
        (
            "ThirdPartyNotices.txt",
            include_bytes!(concat!(env!("OUT_DIR"), "/ThirdPartyNotices.txt")).as_slice(),
        ),
        ("onnxruntime.dll", DLL),
    ] {
        let path = dir.join(name);
        if !read(&path, bytes.len() as u64).is_ok_and(|data| data == bytes) {
            atomic(&path, bytes)?;
        }
    }
    // Block changes and replacement from the final comparison through LoadLibrary.
    let path = dir.join("onnxruntime.dll");
    check(&path)?;
    let file = File::options()
        .read(true)
        .share_mode(1)
        .open(&path)
        .map_err(err)?;
    let mut bytes = Vec::new();
    (&file)
        .take(DLL.len() as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes != DLL {
        return Err("Bundled runtime verification failed".into());
    }
    Ok((path, Some(file)))
}

#[cfg(all(test, bundled_ort))]
#[test]
fn bundled_runtime() {
    let dir = std::env::temp_dir().join(format!("viro-ort-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("LOCALAPPDATA", &dir)
        .env("VIRO_TEST_ORT_PARENT", std::process::id().to_string())
        .args([
            "--exact",
            "--ignored",
            "semantic::runtime::tests_runtime_child",
        ])
        .status()
        .unwrap();
    let installed = dir
        .join("Viro/runtime/ort-1.32.0-x64/onnxruntime.dll")
        .is_file();
    fs::remove_dir_all(dir).unwrap();
    assert!(status.success() && installed);
}

#[cfg(all(test, bundled_ort))]
#[test]
#[ignore = "isolated child only"]
fn tests_runtime_child() {
    let Ok(parent) = std::env::var("VIRO_TEST_ORT_PARENT") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("viro-ort-{}", parent.parse::<u32>().unwrap()));
    assert_eq!(base().unwrap(), root.join("Viro"));
    let (dll, guard) = locate().unwrap();
    drop(guard);
    fs::write(&dll, b"corrupt").unwrap();
    let (repaired, _guard) = locate().unwrap();
    assert_eq!(repaired, dll);
    assert!(fs::write(&dll, b"replace").is_err());
    let _env = ort::init_from(repaired).unwrap().build().unwrap();
    assert!(
        ort::info().contains("git-commit-id=fab30a4"),
        "{}",
        ort::info()
    );
}
