use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use ricecoder_tui::performance::PerformanceProfiler;
use ricecoder_tui::{
    ContentCache, CpuMonitor, DiffRenderOptimizer, FileOperationType, HistoryLimits, JobId,
    JobPriority, JobQueue, JobResult, JobTask, LazyLoadConfig, LazyMessageHistory, LeakSeverity,
    MemoryProfiler, MemoryTracker, ProgressReporter, ProgressStatus, RenderPerformanceTracker,
    ThemeSwitchPerformance, VirtualScrollManager,
};

fn msgs(h: &LazyMessageHistory, start: usize, count: usize) -> Vec<String> {
    h.visible_messages(start, count)
        .into_iter()
        .cloned()
        .collect()
}

#[test]
fn lazy_config_default_values() {
    let c = LazyLoadConfig::default();
    assert_eq!(c.chunk_size, 50);
    assert_eq!(c.max_chunks, 10);
}

#[test]
fn lazy_history_evicts_oldest_beyond_capacity() {
    let mut h = LazyMessageHistory::new(LazyLoadConfig {
        chunk_size: 2,
        max_chunks: 2,
    });
    for i in 0..6 {
        h.add_message(format!("m{i}"));
    }
    assert_eq!(h.total_count(), 6);
    assert_eq!(h.loaded_count(), 4);
    assert_eq!(msgs(&h, 2, 4), vec!["m2", "m3", "m4", "m5"]);
    assert!(msgs(&h, 0, 2).is_empty());
    assert_eq!(msgs(&h, 0, 3), vec!["m2"]);
}

#[test]
fn lazy_history_visible_bounds_and_clear() {
    let mut h = LazyMessageHistory::new(LazyLoadConfig::default());
    for i in 0..5 {
        h.add_message(format!("m{i}"));
    }
    assert_eq!(msgs(&h, 1, 2), vec!["m1", "m2"]);
    assert_eq!(msgs(&h, 3, 100), vec!["m3", "m4"]);
    assert!(msgs(&h, 5, 3).is_empty());
    assert!(msgs(&h, 2, 0).is_empty());
    h.clear();
    assert_eq!(h.total_count(), 0);
    assert_eq!(h.loaded_count(), 0);
    assert!(msgs(&h, 0, 10).is_empty());
}

#[test]
fn diff_optimizer_thresholds() {
    let o = DiffRenderOptimizer::new();
    assert_eq!(o.max_lines_per_render, 1000);
    assert!(o.enable_syntax_highlighting);
    assert!(!o.is_large_diff(2000));
    assert!(o.is_large_diff(2001));
    assert_eq!(o.recommended_chunk_size(500), 500);
    assert_eq!(o.recommended_chunk_size(3000), 500);
    assert!(!o.should_disable_syntax_highlighting(5000));
    assert!(o.should_disable_syntax_highlighting(5001));
}

#[test]
fn render_tracker_empty_state() {
    let t = RenderPerformanceTracker::new();
    assert_eq!(t.average_frame_time(), Duration::ZERO);
    assert_eq!(t.current_fps(), 0.0);
    assert!(!t.is_meeting_target());
    let m = t.metrics();
    assert_eq!(m.frame_count, 0);
    assert_eq!(m.drop_rate, 0.0);
    assert_eq!(m.target_fps, 60.0);
}

#[test]
fn render_tracker_fast_frames_meet_target() {
    let mut t = RenderPerformanceTracker::new();
    for _ in 0..10 {
        t.record_frame(Duration::from_millis(10));
    }
    assert_eq!(t.frame_count, 10);
    assert_eq!(t.dropped_frames, 0);
    assert_eq!(t.average_frame_time(), Duration::from_millis(10));
    assert!((t.current_fps() - 100.0).abs() < 1e-6);
    assert!(t.is_meeting_target());
    let m = t.metrics();
    assert_eq!(m.average_frame_time_ms, 10.0);
    assert_eq!(m.drop_rate, 0.0);
}

#[test]
fn render_tracker_slow_frames_drop_and_history_cap() {
    let mut t = RenderPerformanceTracker::new();
    t.max_history_size = 3;
    for _ in 0..5 {
        t.record_frame(Duration::from_millis(50));
    }
    assert_eq!(t.frame_times.len(), 3);
    assert_eq!(t.dropped_frames, 5);
    assert!(!t.is_meeting_target());
    let m = t.metrics();
    assert_eq!(m.drop_rate, 1.0);
    assert_eq!(m.dropped_frames, 5);
}

#[test]
fn render_tracker_zero_duration_frames_yield_zero_fps() {
    let mut t = RenderPerformanceTracker::new();
    t.record_frame(Duration::ZERO);
    assert_eq!(t.current_fps(), 0.0);
    assert_eq!(t.dropped_frames, 0);
}

#[test]
fn memory_tracker_usage_and_peak() {
    let t = MemoryTracker::new();
    t.update_usage(100);
    assert_eq!(t.current_usage(), 100);
    assert_eq!(t.peak_usage(), 100);
    t.update_usage(40);
    assert_eq!(t.current_usage(), 40);
    assert_eq!(t.peak_usage(), 100);
    t.add_usage(200);
    assert_eq!(t.current_usage(), 240);
    assert_eq!(t.peak_usage(), 240);
    t.subtract_usage(140);
    assert_eq!(t.current_usage(), 100);
    assert_eq!(t.peak_usage(), 240);
}

#[test]
fn memory_tracker_limit() {
    let unlimited = MemoryTracker::new();
    unlimited.update_usage(u64::MAX / 2);
    assert!(!unlimited.is_limit_exceeded());
    let t = MemoryTracker::new().with_limit(50);
    t.update_usage(50);
    assert!(!t.is_limit_exceeded());
    t.add_usage(1);
    assert!(t.is_limit_exceeded());
}

#[tokio::test]
async fn memory_tracker_breakdown_includes_caches() {
    let t = MemoryTracker::new();
    t.update_usage(7);
    t.update_cache_size("diff", 11).await;
    t.update_cache_size("diff", 12).await;
    t.update_cache_size("msgs", 3).await;
    let b = t.usage_breakdown().await;
    assert_eq!(b["total"], 7);
    assert_eq!(b["peak"], 7);
    assert_eq!(b["cache_diff"], 12);
    assert_eq!(b["cache_msgs"], 3);
    assert_eq!(b.len(), 4);
}

#[test]
fn virtual_scroll_clamps_offsets() {
    let mut v = VirtualScrollManager::new(100, 10);
    assert_eq!(v.max_scroll_offset(), 90);
    v.set_scroll_offset(500);
    assert_eq!(v.scroll_offset, 90);
    v.scroll_up(30);
    assert_eq!(v.scroll_offset, 60);
    v.scroll_up(1000);
    assert_eq!(v.scroll_offset, 0);
    v.scroll_down(25);
    assert_eq!(v.visible_range(), (25, 35));
    v.scroll_down(1000);
    assert_eq!(v.visible_range(), (90, 100));
}

#[test]
fn virtual_scroll_visibility_and_percentage() {
    let mut v = VirtualScrollManager::new(100, 10);
    v.set_scroll_offset(45);
    assert!(v.is_visible(45));
    assert!(v.is_visible(54));
    assert!(!v.is_visible(44));
    assert!(!v.is_visible(55));
    assert!((v.scroll_percentage() - 0.5).abs() < 1e-9);
    let small = VirtualScrollManager::new(5, 10);
    assert_eq!(small.scroll_percentage(), 0.0);
    assert_eq!(small.visible_range(), (0, 5));
}

#[test]
fn virtual_scroll_height_estimation_averages() {
    let mut v = VirtualScrollManager::new(10, 3);
    assert_eq!(v.estimated_total_height(), 10);
    v.record_item_height(0, 2);
    v.record_item_height(1, 4);
    assert_eq!(v.average_item_height, 3);
    assert_eq!(v.estimated_total_height(), 30);
    v.record_item_height(1, 6);
    assert_eq!(v.average_item_height, 4);
}

#[tokio::test]
async fn content_cache_get_put_stats() {
    let c: ContentCache<String> = ContentCache::new(10);
    assert_eq!(c.get("a").await, None);
    c.put("a".into(), "va".into(), 5).await;
    c.put("b".into(), "vb".into(), 7).await;
    assert_eq!(c.get("a").await.as_deref(), Some("va"));
    let s = c.stats().await;
    assert_eq!(s.entries, 2);
    assert_eq!(s.max_size, 10);
    assert_eq!(s.size_bytes, 12);
    assert_eq!(s.hit_rate, 0.0);
    c.clear().await;
    let s = c.stats().await;
    assert_eq!(s.entries, 0);
    assert_eq!(s.size_bytes, 0);
    assert_eq!(c.get("a").await, None);
}

#[tokio::test]
async fn content_cache_evicts_least_accessed() {
    let c: ContentCache<u32> = ContentCache::new(2);
    c.put("hot".into(), 1, 10).await;
    c.put("cold".into(), 2, 20).await;
    assert_eq!(c.get("hot").await, Some(1));
    assert_eq!(c.get("hot").await, Some(1));
    c.put("new".into(), 3, 30).await;
    assert_eq!(c.get("cold").await, None);
    assert_eq!(c.get("hot").await, Some(1));
    assert_eq!(c.get("new").await, Some(3));
    let s = c.stats().await;
    assert_eq!(s.entries, 2);
    assert_eq!(s.size_bytes, 40);
}

#[tokio::test]
async fn content_cache_zero_capacity_still_stores_one() {
    let c: ContentCache<u32> = ContentCache::new(0);
    c.put("a".into(), 1, 4).await;
    c.put("b".into(), 2, 6).await;
    let s = c.stats().await;
    assert_eq!(s.entries, 1);
    assert_eq!(s.size_bytes, 6);
    assert_eq!(c.get("b").await, Some(2));
}

async fn drain(q: &mut JobQueue) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        q.process_jobs().await;
        let s = q.stats();
        if s.queued_jobs == 0 && s.active_jobs == 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("jobs did not drain: {:?}", q.stats());
}

#[test]
fn job_priority_ordering() {
    assert!(JobPriority::Critical > JobPriority::High);
    assert!(JobPriority::High > JobPriority::Normal);
    assert!(JobPriority::Normal > JobPriority::Low);
}

#[test]
fn job_queue_submit_assigns_incrementing_ids_and_stats() {
    let mut q = JobQueue::new();
    let a = q.submit_job(
        JobTask::Custom {
            name: "a".into(),
            data: serde_json::Value::Null,
        },
        JobPriority::Low,
    );
    let b = q.submit_job(
        JobTask::NetworkRequest {
            url: "http://127.0.0.1".into(),
            method: "GET".into(),
        },
        JobPriority::High,
    );
    assert_eq!(a, JobId(0));
    assert_eq!(b, JobId(1));
    let s = q.stats();
    assert_eq!(s.queued_jobs, 2);
    assert_eq!(s.active_jobs, 0);
    assert_eq!(s.max_concurrent, 5);
    assert_eq!(s.total_submitted, 2);
    let dbg = format!("{q:?}");
    assert!(dbg.contains("max_concurrent: 5"));
    assert!(dbg.contains("<0 callbacks>"));
}

#[test]
fn job_queue_cancel_queued_job_returns_false_and_removes() {
    let mut q = JobQueue::new();
    let id = q.submit_job(
        JobTask::Custom {
            name: "x".into(),
            data: serde_json::Value::Null,
        },
        JobPriority::Normal,
    );
    assert!(!q.cancel_job(&id));
    assert_eq!(q.stats().queued_jobs, 0);
    assert!(!q.cancel_job(&JobId(99)));
}

#[test]
fn job_task_debug_formats() {
    let t = JobTask::Async(Box::new(|| Box::pin(async { JobResult::Cancelled })));
    assert_eq!(format!("{t:?}"), "JobTask::Async(<function>)");
    let t = JobTask::FileOperation {
        path: "p".into(),
        operation: FileOperationType::Delete,
    };
    let s = format!("{t:?}");
    assert!(s.contains("FileOperation") && s.contains("Delete"));
    let t = JobTask::NetworkRequest {
        url: "u".into(),
        method: "POST".into(),
    };
    let s = format!("{t:?}");
    assert!(s.contains("\"u\"") && s.contains("POST"));
    let t = JobTask::Custom {
        name: "n".into(),
        data: serde_json::json!({"k": 1}),
    };
    let s = format!("{t:?}");
    assert!(s.contains("\"n\"") && s.contains("<json>"));
}

#[tokio::test]
async fn job_queue_runs_async_task_and_invokes_callback() {
    let mut q = JobQueue::new();
    let got: Arc<Mutex<Vec<JobResult>>> = Arc::default();
    let sink = Arc::clone(&got);
    q.submit_job_with_callback(
        JobTask::Async(Box::new(|| {
            Box::pin(async { JobResult::Success(serde_json::json!(42)) })
        })),
        JobPriority::Critical,
        move |r| sink.lock().unwrap().push(r),
    );
    drain(&mut q).await;
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 1);
    assert!(matches!(&got[0], JobResult::Success(v) if *v == serde_json::json!(42)));
}

#[tokio::test]
async fn job_queue_respects_concurrency_limit() {
    let mut q = JobQueue::new();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    for _ in 0..7 {
        let g = Arc::clone(&gate);
        q.submit_job(
            JobTask::Async(Box::new(move || {
                Box::pin(async move {
                    g.acquire().await.unwrap().forget();
                    JobResult::Success(serde_json::Value::Null)
                })
            })),
            JobPriority::Normal,
        );
    }
    q.process_jobs().await;
    let s = q.stats();
    assert_eq!(s.active_jobs, 5);
    assert_eq!(s.queued_jobs, 2);
    gate.add_permits(7);
    drain(&mut q).await;
}

#[tokio::test]
async fn job_queue_cancel_active_job_reports_cancelled() {
    let mut q = JobQueue::new();
    let got: Arc<Mutex<Vec<JobResult>>> = Arc::default();
    let sink = Arc::clone(&got);
    let id = q.submit_job_with_callback(
        JobTask::Async(Box::new(|| {
            Box::pin(async {
                std::future::pending::<()>().await;
                JobResult::Success(serde_json::Value::Null)
            })
        })),
        JobPriority::Normal,
        move |r| sink.lock().unwrap().push(r),
    );
    q.process_jobs().await;
    assert_eq!(q.stats().active_jobs, 1);
    assert!(q.cancel_job(&id));
    assert_eq!(q.stats().active_jobs, 0);
}

#[tokio::test]
async fn job_queue_file_operations_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    let dst = dir.path().join("b.txt");
    let results: Arc<Mutex<Vec<JobResult>>> = Arc::default();
    let mut q = JobQueue::new();

    let ops = vec![
        (src.clone(), FileOperationType::Write(b"hello".to_vec())),
        (src.clone(), FileOperationType::Read),
        (src.clone(), FileOperationType::Copy(dst.clone())),
        (dst.clone(), FileOperationType::Delete),
    ];
    for (path, operation) in ops {
        let sink = Arc::clone(&results);
        q.submit_job_with_callback(
            JobTask::FileOperation { path, operation },
            JobPriority::Normal,
            move |r| sink.lock().unwrap().push(r),
        );
        drain(&mut q).await;
    }
    let r = results.lock().unwrap();
    assert_eq!(r.len(), 4);
    assert!(matches!(&r[0], JobResult::Success(v) if v.is_null()));
    assert!(matches!(&r[1], JobResult::Success(v) if v == "hello"));
    assert!(matches!(&r[2], JobResult::Success(v) if v.is_null()));
    assert!(matches!(&r[3], JobResult::Success(v) if v.is_null()));
    assert!(src.exists());
    assert!(!dst.exists());
}

#[tokio::test]
async fn job_queue_file_operation_errors() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.txt");
    let bad_parent = dir.path().join("nodir").join("f.txt");
    let results: Arc<Mutex<Vec<JobResult>>> = Arc::default();
    let mut q = JobQueue::new();
    let ops = vec![
        (missing.clone(), FileOperationType::Read),
        (bad_parent, FileOperationType::Write(vec![1])),
        (missing.clone(), FileOperationType::Delete),
        (
            missing.clone(),
            FileOperationType::Copy(dir.path().join("d.txt")),
        ),
    ];
    for (path, operation) in ops {
        let sink = Arc::clone(&results);
        q.submit_job_with_callback(
            JobTask::FileOperation { path, operation },
            JobPriority::Normal,
            move |r| sink.lock().unwrap().push(r),
        );
        drain(&mut q).await;
    }
    let r = results.lock().unwrap();
    let msgs: Vec<&str> = r
        .iter()
        .map(|x| match x {
            JobResult::Error(m) => m.as_str(),
            other => panic!("expected error, got {other:?}"),
        })
        .collect();
    assert!(msgs[0].starts_with("Failed to read file"));
    assert!(msgs[1].starts_with("Failed to write file"));
    assert!(msgs[2].starts_with("Failed to delete file"));
    assert!(msgs[3].starts_with("Failed to copy file"));
}

#[tokio::test]
async fn job_queue_custom_and_network_tasks_complete() {
    let results: Arc<Mutex<Vec<JobResult>>> = Arc::default();
    let count = Arc::new(AtomicUsize::new(0));
    let mut q = JobQueue::new();
    for task in [
        JobTask::Custom {
            name: "idx".into(),
            data: serde_json::Value::Null,
        },
        JobTask::NetworkRequest {
            url: "http://127.0.0.1:1".into(),
            method: "GET".into(),
        },
    ] {
        let sink = Arc::clone(&results);
        let c = Arc::clone(&count);
        q.submit_job_with_callback(task, JobPriority::High, move |r| {
            c.fetch_add(1, Ordering::SeqCst);
            sink.lock().unwrap().push(r);
        });
    }
    drain(&mut q).await;
    assert_eq!(count.load(Ordering::SeqCst), 2);
    let r = results.lock().unwrap();
    let texts: Vec<String> = r
        .iter()
        .map(|x| match x {
            JobResult::Success(v) => v.as_str().unwrap().to_string(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert!(texts.contains(&"Custom task 'idx' completed".to_string()));
    assert!(texts.contains(&"Network request completed".to_string()));
}

#[tokio::test]
async fn job_queue_panicking_task_reports_error() {
    let mut q = JobQueue::new();
    let got: Arc<Mutex<Vec<JobResult>>> = Arc::default();
    let sink = Arc::clone(&got);
    q.submit_job_with_callback(
        JobTask::Async(Box::new(|| Box::pin(async { panic!("boom") }))),
        JobPriority::Normal,
        move |r| sink.lock().unwrap().push(r),
    );
    drain(&mut q).await;
    let got = got.lock().unwrap();
    assert!(matches!(&got[0], JobResult::Error(m) if m == "Task panicked"));
}

#[tokio::test]
async fn job_queue_progress_subscription_and_cleanup() {
    let mut q = JobQueue::new();
    assert!(q.subscribe_progress(&JobId(1)).await.is_none());
    {
        let mut r = q.progress_reporter_mut().write().await;
        r.create_tracker("job_1", 4);
    }
    let mut rx = q.subscribe_progress(&JobId(1)).await.expect("subscribed");
    q.progress_reporter()
        .write()
        .await
        .update_progress("job_1", 2, "half")
        .unwrap();
    let u = rx.recv().await.unwrap();
    assert_eq!(u.progress, 0.5);
    assert_eq!(u.message, "half");
    assert_eq!(u.status, ProgressStatus::Running);
    q.progress_reporter()
        .write()
        .await
        .complete_operation("job_1", "done")
        .unwrap();
    q.cleanup_progress().await;
    assert!(q
        .progress_reporter()
        .read()
        .await
        .get_tracker("job_1")
        .is_none());
}

#[test]
fn progress_reporter_lifecycle() {
    let mut r = ProgressReporter::new();
    {
        let t = r.create_tracker("op", 4);
        assert_eq!(t.status, ProgressStatus::Starting);
        assert_eq!(t.progress(), 0.0);
        assert!(t.estimated_remaining().is_none());
    }
    let mut rx = r.subscribe("op").unwrap();
    r.update_progress("op", 1, "q").unwrap();
    assert_eq!(r.get_tracker("op").unwrap().current_step, 1);
    r.update_progress("op", 99, "over").unwrap();
    assert_eq!(r.get_tracker("op").unwrap().current_step, 4);
    assert_eq!(rx.try_recv().unwrap().progress, 0.25);
    assert_eq!(rx.try_recv().unwrap().progress, 1.0);
    assert_eq!(r.active_trackers().len(), 1);
    assert_eq!(r.stats().active_trackers, 1);
    r.complete_operation("op", "ok").unwrap();
    let u = rx.try_recv().unwrap();
    assert_eq!(u.status, ProgressStatus::Completed);
    assert_eq!(u.message, "ok");
    let s = r.stats();
    assert_eq!(
        (s.total_trackers, s.completed_trackers, s.active_trackers),
        (1, 1, 0)
    );
    r.cleanup_completed();
    assert!(r.get_tracker("op").is_none());
    assert!(r.subscribe("op").is_none());
}

#[test]
fn progress_reporter_missing_operation_errors() {
    let mut r = ProgressReporter::new();
    for res in [
        r.update_progress("nope", 1, "m"),
        r.complete_operation("nope", "m"),
        r.fail_operation("nope", "e"),
    ] {
        assert_eq!(res.unwrap_err(), "Progress tracker not found: nope");
    }
    assert!(r.create_nested_tracker("nope", "child", 1).is_none());
}

#[test]
fn progress_reporter_failure_and_cleanup() {
    let mut r = ProgressReporter::new();
    r.create_tracker("a", 2);
    r.create_tracker("b", 2);
    let mut rx = r.subscribe("a").unwrap();
    r.update_progress("a", 1, "x").unwrap();
    r.fail_operation("a", "disk").unwrap();
    let _ = rx.try_recv().unwrap();
    let u = rx.try_recv().unwrap();
    assert_eq!(u.status, ProgressStatus::Failed("disk".into()));
    assert_eq!(u.message, "Failed: disk");
    assert_eq!(u.progress, 0.5);
    let s = r.stats();
    assert_eq!(s.failed_trackers, 1);
    assert_eq!(s.total_trackers, 2);
    r.cleanup_completed();
    assert!(r.get_tracker("a").is_none());
    assert!(r.get_tracker("b").is_some());
}

#[test]
fn progress_zero_step_tracker_is_complete() {
    let mut r = ProgressReporter::new();
    r.create_tracker("z", 0);
    let mut rx = r.subscribe("z").unwrap();
    r.update_progress("z", 5, "m").unwrap();
    assert_eq!(rx.try_recv().unwrap().progress, 1.0);
    assert_eq!(r.get_tracker("z").unwrap().progress(), 1.0);
}

#[test]
fn nested_tracker_combined_progress() {
    let mut r = ProgressReporter::new();
    r.create_tracker("p", 2);
    r.update_progress("p", 2, "").unwrap();
    {
        let n = r.create_nested_tracker("p", "c1", 2).unwrap();
        assert_eq!(n.parent_id.as_deref(), Some("p"));
        n.current_step = 1;
    }
    r.create_nested_tracker("p", "c2", 2).unwrap();
    assert!(r.subscribe("c1").is_some());
    let p = r.get_tracker("p").unwrap();
    assert_eq!(p.nested_trackers.len(), 2);
    let expected = 1.0 * 0.5 + 0.5 * 0.25 + 0.0;
    assert!((p.combined_progress() - expected).abs() < 1e-6);
    let leaf = &p.nested_trackers[0];
    assert_eq!(leaf.combined_progress(), 0.5);
}

#[test]
fn tracker_estimated_remaining_when_partial() {
    let mut r = ProgressReporter::new();
    r.create_tracker("t", 4);
    r.update_progress("t", 2, "").unwrap();
    let t = r.get_tracker("t").unwrap();
    assert!(t.estimated_remaining().is_some());
    assert!(t.elapsed() >= Duration::ZERO);
    r.complete_operation("t", "").unwrap();
    assert!(r.get_tracker("t").unwrap().estimated_remaining().is_none());
}

#[test]
fn profiler_disabled_returns_no_handle() {
    let p = Arc::new(Mutex::new(PerformanceProfiler::new()));
    assert!(!p.lock().unwrap().is_enabled());
    assert!(PerformanceProfiler::start_span(&p, "x").is_none());
    p.lock().unwrap().end_span();
    assert_eq!(p.lock().unwrap().stats().total_spans, 0);
    assert!(!p.lock().unwrap().stats().enabled);
}

#[test]
fn profiler_records_nested_spans_and_flame_graph() {
    let p = Arc::new(Mutex::new(PerformanceProfiler::new()));
    p.lock().unwrap().enable();
    assert!(p.lock().unwrap().is_enabled());
    {
        let _outer = PerformanceProfiler::start_span(&p, "outer").unwrap();
        p.lock().unwrap().add_metadata("k", "v");
        {
            let _inner = PerformanceProfiler::start_span(&p, "inner").unwrap();
            assert_eq!(p.lock().unwrap().stats().active_spans, 2);
        }
        assert_eq!(p.lock().unwrap().stats().total_spans, 1);
    }
    let g = p.lock().unwrap();
    let s = g.stats();
    assert_eq!(s.total_spans, 2);
    assert_eq!(s.active_spans, 0);
    assert!(s.enabled);
    assert!(s.avg_span_duration <= s.total_duration);
    let flame = g.generate_flame_graph();
    let lines: Vec<&str> = flame.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("inner "));
    assert!(lines[1].starts_with("inner;outer "));
}

#[test]
fn profiler_add_metadata_without_active_span_is_noop() {
    let mut p = PerformanceProfiler::new();
    p.enable();
    p.add_metadata("a", "b");
    assert_eq!(p.stats().active_spans, 0);
    assert_eq!(p.generate_flame_graph(), "");
}

#[test]
fn profiler_clear_and_disable() {
    let p = Arc::new(Mutex::new(PerformanceProfiler::new()));
    p.lock().unwrap().enable();
    drop(PerformanceProfiler::start_span(&p, "s"));
    assert_eq!(p.lock().unwrap().stats().total_spans, 1);
    p.lock().unwrap().clear();
    assert_eq!(p.lock().unwrap().stats().total_spans, 0);
    p.lock().unwrap().disable();
    assert!(PerformanceProfiler::start_span(&p, "s").is_none());
    let s = p.lock().unwrap().stats();
    assert_eq!(s.avg_span_duration, Duration::ZERO);
}

#[test]
fn profiler_memory_safety_validation() {
    let p = Arc::new(Mutex::new(PerformanceProfiler::new()));
    assert!(p.lock().unwrap().validate_memory_safety().is_ok());
    p.lock().unwrap().enable();
    drop(PerformanceProfiler::start_span(&p, "s"));
    let res = p.lock().unwrap().validate_memory_safety();
    assert!(res.is_ok(), "{res:?}");
}

#[test]
fn cpu_monitor_samples_and_averages() {
    let mut m = CpuMonitor::new();
    assert!(m.current_stats().is_none());
    assert!(m.average_usage(5).is_none());
    assert!(m.history().is_empty());
    m.record_sample(10.0, 5.0, 4);
    m.record_sample(30.0, 15.0, 8);
    let c = m.current_stats().unwrap();
    assert_eq!(c.user_percent, 30.0);
    assert_eq!(c.total_percent, 45.0);
    assert_eq!(c.thread_count, 8);
    assert_eq!(m.history().len(), 2);
    let a = m.average_usage(10).unwrap();
    assert_eq!(a.user_percent, 20.0);
    assert_eq!(a.system_percent, 10.0);
    assert_eq!(a.total_percent, 30.0);
    assert_eq!(a.thread_count, 6);
    let last = m.average_usage(1).unwrap();
    assert_eq!(last.user_percent, 30.0);
    assert!(m.average_usage(0).is_none());
}

#[test]
fn cpu_monitor_caps_history_at_100() {
    let mut m = CpuMonitor::new();
    for i in 0..150 {
        m.record_sample(i as f64, 0.0, 1);
    }
    let h = m.history();
    assert_eq!(h.len(), 100);
    assert_eq!(h[0].user_percent, 50.0);
}

#[test]
fn memory_profiler_tracks_allocations() {
    let mut m = MemoryProfiler::new();
    m.record_allocation(100, 1000);
    m.record_allocation(50, 800);
    m.record_deallocation(100, 700);
    let s = m.current_stats();
    assert_eq!(s.total_allocated, 150);
    assert_eq!(s.total_deallocated, 100);
    assert_eq!(s.current_live, 1);
    assert_eq!(s.peak_heap_size, 1000);
    assert_eq!(s.allocation_count, 2);
    assert_eq!(s.deallocation_count, 1);
    let h = m.history();
    assert_eq!(h.len(), 3);
    assert_eq!(h[2].deallocated_bytes, 100);
    assert_eq!(h[2].live_objects, 1);
    m.record_deallocation(1, 0);
    m.record_deallocation(1, 0);
    assert_eq!(m.current_stats().current_live, 0);
}

#[test]
fn memory_profiler_caps_history() {
    let mut m = MemoryProfiler::new();
    for _ in 0..1200 {
        m.record_allocation(1, 1);
    }
    assert_eq!(m.history().len(), 1000);
    assert_eq!(m.current_stats().allocation_count, 1200);
}

#[test]
fn memory_profiler_leak_detection() {
    let mut m = MemoryProfiler::new();
    assert!(m.detect_leaks().is_empty());
    for _ in 0..4 {
        m.record_allocation(1, 1);
    }
    assert!(m.detect_leaks().is_empty());
    let mut growing = MemoryProfiler::new();
    for _ in 0..10 {
        growing.record_allocation(1, 1);
    }
    let leaks = growing.detect_leaks();
    assert_eq!(leaks.len(), 1);
    assert_eq!(leaks[0].severity, LeakSeverity::High);
    assert_eq!(leaks[0].live_objects, 10);
    assert_eq!(leaks[0].trend, "increasing");
    assert_eq!(
        leaks[0].description,
        "Live object count steadily increasing"
    );

    let mut shrinking = MemoryProfiler::new();
    for _ in 0..10 {
        shrinking.record_allocation(1, 1);
    }
    for _ in 0..9 {
        shrinking.record_deallocation(1, 1);
    }
    assert!(
        shrinking.detect_leaks().is_empty(),
        "shrinking object count is not a leak"
    );

    let mut flat = MemoryProfiler::new();
    for _ in 0..5 {
        flat.record_allocation(1, 1);
        flat.record_deallocation(1, 1);
    }
    assert!(flat.detect_leaks().is_empty());
}

#[test]
fn history_limits_defaults_and_builders() {
    let d = HistoryLimits::new();
    assert_eq!(d.max_messages, 10000);
    assert_eq!(d.max_sessions, 100);
    assert_eq!(d.max_undo_steps, 100);
    assert_eq!(d.max_cache_size, 100 * 1024 * 1024);
    assert_eq!(d.max_memory_usage, 500 * 1024 * 1024);
    let l = HistoryLimits::new()
        .with_max_messages(1)
        .with_max_sessions(2)
        .with_max_undo_steps(3)
        .with_max_cache_size(4)
        .with_max_memory_usage(5);
    assert_eq!(
        (
            l.max_messages,
            l.max_sessions,
            l.max_undo_steps,
            l.max_cache_size,
            l.max_memory_usage
        ),
        (1, 2, 3, 4, 5)
    );
}

#[test]
fn theme_switch_performance_average_and_threshold() {
    let mut t = ThemeSwitchPerformance::default();
    assert!(t.is_performant());
    t.record_switch(40);
    t.record_switch(80);
    assert_eq!(t.switch_count, 2);
    assert_eq!(t.last_switch_time_ms, 80);
    assert_eq!(t.average_switch_time_ms, 60);
    assert!(t.is_performant());
    t.record_switch(100);
    assert!(!t.is_performant());
    let mut slow_avg = ThemeSwitchPerformance::default();
    slow_avg.record_switch(500);
    slow_avg.record_switch(10);
    assert!(!slow_avg.is_performant());
}
