//! The construct job's plug point in the host (rust/aipbot/src/host/service/construct.rs): the target read from the data dir's jobs/<file>,
//! the crew built over it, the checks of the file name; the drive's future is Send (it runs on the host's workers).

use aipbot::host::service::construct::{crew_of, run_of, target_of};
use aipbot::host::service::proto::{litematic_name_ok, ConstructSpec};
use std::sync::Arc;

fn spec(file: &str) -> ConstructSpec {
    ConstructSpec {
        file: file.into(),
        pos: [100, 64, -200],
        rotation: "NONE".into(),
        mirror: "NONE".into(),
        name: None,
        bots: vec!["Bd1".into()],
        dim: None,
    }
}

#[test]
fn construct_target_from_the_data_dir() {
    let dir = std::env::temp_dir().join(format!("aipbot-construct-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("jobs")).unwrap();
    let src = format!(
        "{}/tests/fixtures/litematic/sorter-cell.litematic",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::copy(&src, dir.join("jobs").join("j1.litematic")).unwrap();
    let t = target_of(&dir, &spec("j1.litematic")).expect("target");
    assert!(
        t.n > 0 && !t.items.is_empty(),
        "a target with cells and items"
    );
    let e = target_of(&dir, &spec("j2.litematic"))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(e.code, "not_found");
    std::fs::write(dir.join("jobs").join("bad.litematic"), b"not nbt").unwrap();
    let e = target_of(&dir, &spec("bad.litematic"))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(e.code, "invalid");
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|_| {});
    let crew = crew_of(t, Arc::new(|| 0.0), log, Vec::new());
    assert!(!crew.items.is_empty());
    let _run = run_of(crew, "Bd1".into(), Vec::new(), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn litematic_names_are_closed() {
    for ok in ["j1.litematic", "farm-2_x.litematic"] {
        assert!(litematic_name_ok(ok), "{ok}");
    }
    for bad in [
        "../x.litematic",
        "a/b.litematic",
        ".litematic",
        ".x.litematic",
        "x.nbt",
        "x y.litematic",
        "",
    ] {
        assert!(!litematic_name_ok(bad), "{bad}");
    }
}
