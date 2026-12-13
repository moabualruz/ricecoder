//! FileWatcher must deliver batched events from real filesystem changes

use std::{
    fs,
    thread::sleep,
    time::{Duration, Instant},
};

use ricecoder_files::watcher::{FileChangeEvent, FileWatcher, WatcherConfig};
use tempfile::TempDir;
use tokio::sync::broadcast::{error::TryRecvError, Receiver};

use ricecoder_files::watcher::FileChangeBatch;

fn event_name(event: &FileChangeEvent) -> String {
    let path = match event {
        FileChangeEvent::Created(p)
        | FileChangeEvent::Modified(p)
        | FileChangeEvent::Deleted(p) => p,
    };
    path.file_name().unwrap().to_string_lossy().into_owned()
}

fn collect(
    watcher: &FileWatcher,
    rx: &mut Receiver<FileChangeBatch>,
    wanted: &[&str],
) -> Vec<FileChangeBatch> {
    let mut batches: Vec<FileChangeBatch> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let seen: Vec<String> = batches
            .iter()
            .flat_map(|b| &b.events)
            .map(event_name)
            .collect();
        if wanted.iter().all(|w| seen.iter().any(|s| s == w)) {
            break;
        }
        watcher.process_pending_events().unwrap();
        loop {
            match rx.try_recv() {
                Ok(batch) => {
                    batches.push(batch);
                }
                Err(TryRecvError::Empty) => break,
                Err(e) => panic!("receiver error: {e}"),
            }
        }
        sleep(Duration::from_millis(20));
    }
    batches
}

fn started(config: WatcherConfig, dir: &TempDir) -> (FileWatcher, Receiver<FileChangeBatch>) {
    let mut watcher = FileWatcher::with_config(config).unwrap();
    let rx = watcher.subscribe();
    watcher.watch(dir.path()).unwrap();
    watcher.start().unwrap();
    sleep(Duration::from_millis(300));
    (watcher, rx)
}

fn fast() -> WatcherConfig {
    WatcherConfig {
        debounce_delay: Duration::from_millis(50),
        ..WatcherConfig::default()
    }
}

#[test]
fn file_creation_is_delivered_as_a_batch() {
    let dir = TempDir::new().unwrap();
    let (watcher, mut rx) = started(fast(), &dir);

    fs::write(dir.path().join("a.txt"), "x").unwrap();

    let batches = collect(&watcher, &mut rx, &["a.txt"]);
    let names: Vec<_> = batches
        .iter()
        .flat_map(|b| &b.events)
        .map(event_name)
        .collect();
    assert!(names.contains(&"a.txt".to_string()), "got {names:?}");
    assert!(batches.iter().all(|b| b.count == b.events.len()));
}

#[test]
fn only_configured_extensions_are_delivered() {
    let dir = TempDir::new().unwrap();
    let config = WatcherConfig {
        file_extensions: vec!["rs".to_string()],
        ..fast()
    };
    let (watcher, mut rx) = started(config, &dir);

    fs::write(dir.path().join("skip.txt"), "x").unwrap();
    fs::write(dir.path().join("keep.rs"), "x").unwrap();

    let batches = collect(&watcher, &mut rx, &["keep.rs"]);
    sleep(Duration::from_millis(500));
    let mut all = batches;
    all.extend(collect(&watcher, &mut rx, &[]));
    let names: Vec<_> = all.iter().flat_map(|b| &b.events).map(event_name).collect();
    assert!(names.contains(&"keep.rs".to_string()), "got {names:?}");
    assert!(!names.contains(&"skip.txt".to_string()), "got {names:?}");
}

#[test]
fn batches_never_exceed_max_batch_size() {
    let dir = TempDir::new().unwrap();
    let config = WatcherConfig {
        max_batch_size: 2,
        ..fast()
    };
    let (watcher, mut rx) = started(config, &dir);

    for i in 0..5 {
        fs::write(dir.path().join(format!("f{i}.txt")), "x").unwrap();
    }

    let names = ["f0.txt", "f1.txt", "f2.txt", "f3.txt", "f4.txt"];
    let batches = collect(&watcher, &mut rx, &names);
    let seen: Vec<String> = batches
        .iter()
        .flat_map(|b| &b.events)
        .map(event_name)
        .collect();
    assert!(
        names.iter().all(|n| seen.iter().any(|s| s == n)),
        "got {seen:?}"
    );
    assert!(batches.iter().all(|b| b.events.len() <= 2));
}
