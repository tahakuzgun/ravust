//! Tidying the store ends after a while, goes on where it stopped, and gets through although builds change the store the whole time.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// A store that three target folders use.
fn store(name: &str) -> PathBuf {
    let top = Path::new(env!("CARGO_TARGET_TMPDIR")).join("limit").join(name);
    let _ = fs::remove_dir_all(&top);
    let store = top.join("store");
    for d in ["entry", "index", "projects"] { fs::create_dir_all(store.join(d)).unwrap(); }
    for i in 0..3 {
        let profile = top.join(format!("target-{i}")).join("debug");
        fs::create_dir_all(&profile).unwrap();
        fs::write(store.join("projects").join(format!("{i:032x}")), profile.to_str().unwrap()).unwrap();
    }
    store
}

/// One run beside builds. `None`: it did not end.
fn tidy(store: &Path) -> Option<Duration> {
    let begun = Instant::now();
    let mut work = Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(store).arg("beside").env("RAVUST_COLD_DIR", store).env("RAVUST_TEST_TIDY", "0").env("RAVUST_TEST_CARGO", "nobody.exe")
        .stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
    while begun.elapsed() < Duration::from_secs(40) {
        if let Some(s) = work.try_wait().unwrap() { assert!(s.success()); return Some(begun.elapsed()); }
        std::thread::sleep(Duration::from_millis(20));
    }
    work.kill().unwrap();
    work.wait().unwrap();
    None
}

#[test]
fn it_ends_and_goes_on_where_it_stopped() {
    let store = store("goes-on");
    // The remains of a deletion. The last step takes them away.
    let rest = store.join("entry").join("gone-1-0123456789abcdef0123456789abcdef");
    fs::create_dir_all(&rest).unwrap();
    let is_over = AtomicBool::new(false);
    let (mut places, mut ended) = (Vec::new(), true);
    std::thread::scope(|s| {
        // Builds that keep something new all the time.
        s.spawn(|| while !is_over.load(Ordering::Relaxed) { let _ = fs::write(store.join("new"), ""); std::thread::sleep(Duration::from_millis(5)); });
        while ended && rest.exists() && places.len() < 20 {
            ended = tidy(&store).is_some();
            places.push(fs::read_to_string(store.join("place")).unwrap_or_default());
            let _ = fs::remove_file(store.join("rests"));
        }
        is_over.store(true, Ordering::Relaxed);
    });
    assert!(ended, "a run never ended, because something new came the whole time");
    assert!(!rest.exists(), "the last step was never reached: {places:?}");
    assert!(places.len() > 2 && places.windows(2).all(|w| w[0] != w[1]), "a run began where the one before did: {places:?}");
}

/// Soon after a long run nobody tidies again, and what is left is not forgotten.
#[test]
fn it_rests() {
    let store = store("rests");
    assert!(tidy(&store).is_some());
    let place = fs::read_to_string(store.join("place")).unwrap();
    fs::File::create(store.join("rests")).unwrap().set_modified(SystemTime::now() + Duration::from_secs(120)).unwrap();
    assert!(tidy(&store).is_some());
    assert_eq!(fs::read_to_string(store.join("place")).unwrap(), place, "it went on at once");
    assert!(store.join("new").is_file(), "no build takes it up");
    fs::File::create(store.join("rests")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(1)).unwrap();
    assert!(tidy(&store).is_some());
    assert_ne!(fs::read_to_string(store.join("place")).unwrap_or_default(), place);
}
