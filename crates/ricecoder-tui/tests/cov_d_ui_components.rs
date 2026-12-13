use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use ricecoder_tui::ui_components::*;

fn row(buf: &ratatui::buffer::Buffer, y: u16) -> String {
    (0..buf.area.width)
        .map(|x| buf[(x, y)].symbol().to_string())
        .collect::<String>()
}

fn text(id: &str, s: &str) -> VirtualNode {
    VirtualNode {
        id: id.into(),
        content: VirtualContent::Text(s.into()),
        style: VirtualStyle::default(),
    }
}

#[tokio::test]
async fn optimistic_updater_apply_confirm_rollback_do_not_fail() {
    let u = OptimisticUpdater::new();
    let upd = OptimisticUpdate {
        id: "1".into(),
        data: serde_json::json!({"k": 1}),
        timestamp: Instant::now(),
    };
    u.apply_update("1".into(), upd.clone()).await;
    u.confirm_update("1").await;
    u.apply_update("2".into(), upd).await;
    u.rollback_update("2").await;
    u.rollback_update("never").await;
    let dbg = format!("{u:?}");
    assert!(dbg.contains("0 strategies"));
}

#[tokio::test]
async fn optimistic_updater_clone_shares_pending_updates() {
    let u = OptimisticUpdater::new();
    let c = u.clone();
    u.apply_update(
        "x".into(),
        OptimisticUpdate {
            id: "x".into(),
            data: serde_json::Value::Null,
            timestamp: Instant::now(),
        },
    )
    .await;
    assert!(format!("{c:?}").contains("\"x\""));
    c.confirm_update("x").await;
    assert!(!format!("{u:?}").contains("\"x\""));
}

#[tokio::test]
async fn loading_manager_lifecycle() {
    let m = LoadingManager::new();
    assert!(m.get_loading_state("a").await.is_none());
    m.start_loading("a".into(), "Working".into()).await;
    let s = m.get_loading_state("a").await.unwrap();
    assert_eq!(s.message, "Working");
    assert_eq!(s.progress, None);
    m.update_progress("a", 0.25).await;
    assert_eq!(m.get_loading_state("a").await.unwrap().progress, Some(0.25));
    m.update_progress("missing", 0.9).await;
    assert!(m.get_loading_state("missing").await.is_none());
    m.finish_loading("a").await;
    assert!(m.get_loading_state("a").await.is_none());
    m.start_loading("b".into(), "B".into()).await;
    m.complete_loading("b").await;
    assert!(m.get_loading_state("b").await.is_none());
}

#[test]
fn virtual_renderer_empty_root_renders_blank_viewport() {
    let r = VirtualRenderer::new((5, 2));
    let buf = r.render();
    assert_eq!(buf.area.width, 5);
    assert_eq!(buf.area.height, 2);
    assert_eq!(row(&buf, 0), "     ");
}

#[test]
fn virtual_renderer_draws_text() {
    let mut r = VirtualRenderer::new((10, 3));
    r.set_root(text("t", "hello"));
    let buf = r.render();
    assert_eq!(row(&buf, 0), "hello     ");
    assert_eq!(row(&buf, 1), "          ");
}

#[test]
fn virtual_renderer_truncates_text_at_viewport_width() {
    let mut r = VirtualRenderer::new((3, 1));
    r.set_root(text("t", "abcdef"));
    assert_eq!(row(&r.render(), 0), "abc");
}

#[test]
fn virtual_renderer_stacks_container_children_and_clips_rows() {
    let mut r = VirtualRenderer::new((4, 2));
    r.set_root(VirtualNode {
        id: "c".into(),
        content: VirtualContent::Container(vec![text("1", "aa"), text("2", "bb"), text("3", "cc")]),
        style: VirtualStyle::default(),
    });
    let buf = r.render();
    assert_eq!(row(&buf, 0), "aa  ");
    assert_eq!(row(&buf, 1), "bb  ");
}

#[test]
fn virtual_style_default_is_empty() {
    let s = VirtualStyle::default();
    assert!(s.fg.is_none());
    assert!(s.bg.is_none());
    assert!(s.modifiers.is_empty());
}

#[test]
fn virtual_list_basics() {
    let mut l = VirtualList::new((0..10).collect::<Vec<i32>>(), 2);
    assert_eq!(l.total_height(), 20);
    assert_eq!(l.visible_items(), &[] as &[i32]);
    assert_eq!(l.visible_items_count(), 0);
    l.set_visible_range(2, 5);
    assert_eq!(l.visible_items(), &[2, 3, 4]);
    assert_eq!(l.visible_items_count(), 3);
    assert_eq!(l.scroll_position(), (2, 10));
    l.set_visible_range(8, 50);
    assert_eq!(l.visible_items(), &[8, 9]);
}

#[test]
fn virtual_list_scroll_by_clamps_to_bounds() {
    let mut l = VirtualList::new((0..10).collect::<Vec<i32>>(), 1);
    l.set_visible_range(0, 4);
    l.scroll_by(3);
    assert_eq!(l.visible_items(), &[3, 4, 5, 6]);
    l.scroll_by(100);
    assert_eq!(l.visible_items(), &[6, 7, 8, 9]);
    l.scroll_by(-2);
    assert_eq!(l.visible_items(), &[4, 5, 6, 7]);
    l.scroll_by(-100);
    assert_eq!(l.visible_items(), &[0, 1, 2, 3]);
}

#[test]
fn virtual_list_update_items_recomputes_height() {
    let mut l = VirtualList::new(vec!["a"], 3);
    assert_eq!(l.total_height(), 3);
    l.update_items(vec!["a", "b", "c", "d"]);
    assert_eq!(l.total_height(), 12);
    assert_eq!(l.scroll_position(), (0, 4));
}

#[tokio::test]
async fn lazy_loader_loads_once_and_caches() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    let l = LazyLoader::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
        42
    });
    assert!(!l.is_fully_loaded().await);
    assert!(!l.is_loading().await);
    assert_eq!(l.get().await, 42);
    assert_eq!(l.get().await, 42);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(l.is_fully_loaded().await);
    assert!(!l.is_loading().await);
}

#[tokio::test]
async fn lazy_loader_clone_shares_cache() {
    let l = LazyLoader::new(|| "v".to_string());
    let c = l.clone();
    assert_eq!(l.get().await, "v");
    assert!(c.is_fully_loaded().await);
    assert!(format!("{c:?}").contains("LazyLoader"));
}
