//! Exercise real storage without changing the profile of the test runner.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};
use viro::semantic::*;

const MODEL: &str =
    "Viro/models/Snowflake/snowflake-arctic-embed-xs/d8c86521100d3556476a063fc2342036d45c106f";

fn run(real: bool) {
    let dir = env::temp_dir().join(format!("viro-xs-{}-{real}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let package = dir.join(MODEL);
    fs::create_dir_all(package.join("onnx")).unwrap();
    if real {
        let source = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join(MODEL);
        for name in ["tokenizer.json", "onnx/model_int8.onnx"] {
            fs::copy(source.join(name), package.join(name)).unwrap();
        }
    }
    let mut worker = Command::new(env::current_exe().unwrap());
    worker
        .args(["--ignored", "--exact", "isolated_worker"])
        .env("LOCALAPPDATA", &dir)
        .env("VIRO_TEST_PARENT", std::process::id().to_string())
        .env("VIRO_TEST_REAL", real.to_string());
    let status = worker.status().unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(status.success());
}

#[test]
fn offline_consent() {
    run(false)
}

#[test]
#[ignore = "requires local XS and Windows ONNX Runtime"]
fn installed_model_lifecycle() {
    run(true)
}

fn offline_retry(dir: &Path, root: &Path, package: &Path) {
    use std::{cell::RefCell, sync::atomic::Ordering};

    let state = dir.join("Viro/semantic");
    let selection = state.join("selected");
    fs::write(&selection, b"previous-revision").unwrap();
    let unchanged = || {
        assert_eq!(fs::read(&selection).unwrap(), b"previous-revision");
        assert!(!enabled(root));
        assert_eq!(fs::read(root.join("data.md")).unwrap(), b"untouched");
    };
    assert!(install(&AtomicBool::new(true), |_| panic!("pre-cancelled")).is_err());
    unchanged();

    // Simulate an interruption after both verified files arrived but before activation.
    let stage = package.with_extension("partial");
    let first = package.join("tokenizer.json").metadata().unwrap().len();
    fs::rename(package, &stage).unwrap();
    let cancel = AtomicBool::new(false);
    let steps = RefCell::new(Vec::new());
    let result = install(&cancel, |bytes| {
        steps.borrow_mut().push(bytes);
        cancel.store(bytes == DOWNLOAD_BYTES, Ordering::Relaxed);
    });
    assert_eq!(result.unwrap_err(), "Cancelled");
    assert_eq!(steps.take(), [first, DOWNLOAD_BYTES]);
    assert!(!installed());
    unchanged();

    // Block only the atomic selection write without consuming actual disk space.
    let obstacle = state.join("selected.writing");
    fs::create_dir(&obstacle).unwrap();
    assert!(install(&AtomicBool::new(false), |bytes| steps
        .borrow_mut()
        .push(bytes))
    .is_err());
    assert_eq!(steps.take(), [first, DOWNLOAD_BYTES]);
    assert!(!stage.exists());
    assert!(installed());
    unchanged();
    fs::remove_dir(obstacle).unwrap();
    // The caller retries selection and verifies the complete lifecycle.
}

#[test]
#[ignore = "subprocess only"]
fn isolated_worker() {
    let Ok(parent) = env::var("VIRO_TEST_PARENT") else {
        return;
    };
    let real = env::var("VIRO_TEST_REAL").unwrap().parse::<bool>().unwrap();
    let dir = env::temp_dir().join(format!("viro-xs-{}-{real}", parent.parse::<u32>().unwrap()));
    assert_eq!(Path::new(&env::var_os("LOCALAPPDATA").unwrap()), dir);
    let root = dir.join("vault");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("data.md"), "untouched").unwrap();
    assert!(!selected());
    assert!(!enabled(&root));
    assert!(configure(&root, true, false).is_err());
    assert!(scores(&root, "sample", &[], false).is_err());
    let package = dir.join(MODEL);
    let tokenizer = package.join("tokenizer.json");
    if real {
        assert!(installed());
        offline_retry(&dir, &root, &package);
        install(&AtomicBool::new(false), |_| panic!("unexpected download")).unwrap();
        assert!(selected());
        assert!(!enabled(&root));
        configure(&root, true, false).unwrap();
        assert!(enabled(&root));
        assert!(!enabled(&dir));
        let docs = ["Rotate a chair".to_owned(), "Bake bread".to_owned()];
        let query = || scores(&root, "turn furniture", &docs, false);
        let result = query().unwrap();
        assert!(result[0] > result[1]);
        let state = dir.join("Viro/semantic");
        let snapshot = fs::read_dir(state)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|ext| ext == "vectors"))
            .unwrap();
        let lock = fs::File::open(snapshot.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(query().is_err());
        assert!(clear(&root).is_err());
        drop(lock);
        let mut partial = fs::read(&snapshot).unwrap();
        partial.pop();
        fs::write(snapshot.with_extension("journal"), partial).unwrap();
        fs::remove_file(&snapshot).unwrap();
        assert_eq!(query().unwrap(), result);
        assert!(!snapshot.with_extension("journal").exists());
        configure(&root, true, true).unwrap();
        assert!(paused(&root));
        assert!(query().is_err());
        configure(&root, true, false).unwrap();
        assert_eq!(query().unwrap(), result);
        clear(&root).unwrap();
        assert_eq!(storage(&root), 0);
        uninstall().unwrap();
        assert!(!installed());
        assert!(!tokenizer.exists());
        assert!(!selected());
        assert!(!enabled(&root));
    } else {
        fs::write(&tokenizer, b"bad").unwrap();
        assert!(!installed());
        assert!(select().is_err());
        assert!(install(&AtomicBool::new(true), |_| panic!("cancelled")).is_err());
        assert!(!selected());
        uninstall().unwrap();
        assert_eq!(fs::read(&tokenizer).unwrap(), b"bad");
    }
    assert_eq!(fs::read(root.join("data.md")).unwrap(), b"untouched");
}
