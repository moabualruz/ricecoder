use ricecoder_tui::tree_widget::{TreeNode, TreeWidget};

fn sample() -> TreeWidget {
    let mut t = TreeWidget::new("root", "Project");
    t.add_node("root", TreeNode::new("src", "src", true));
    t.add_node("root", TreeNode::new("readme", "README.md", false));
    t.add_node("src", TreeNode::new("main", "main.rs", false));
    t
}

#[test]
fn node_new_defaults() {
    let n = TreeNode::new("a", "A", true);
    assert_eq!(n.id, "a");
    assert_eq!(n.name, "A");
    assert!(n.is_dir);
    assert!(!n.expanded);
    assert_eq!(n.depth, 0);
    assert!(!n.has_children());
}

#[test]
fn node_children_dedup_and_removal() {
    let mut n = TreeNode::new("a", "A", true);
    n.add_child("x".into());
    n.add_child("x".into());
    n.add_child("y".into());
    assert_eq!(n.children, vec!["x", "y"]);
    assert!(n.has_children());
    n.remove_child("x");
    assert_eq!(n.children, vec!["y"]);
    n.remove_child("missing");
    assert_eq!(n.children, vec!["y"]);
}

#[test]
fn node_expand_collapse_only_for_dirs() {
    let mut d = TreeNode::new("d", "d", true);
    d.toggle_expanded();
    assert!(d.expanded);
    d.toggle_expanded();
    assert!(!d.expanded);
    d.expand();
    assert!(d.expanded);
    d.collapse();
    assert!(!d.expanded);

    let mut f = TreeNode::new("f", "f", false);
    f.toggle_expanded();
    assert!(!f.expanded);
    f.expand();
    assert!(!f.expanded);
}

#[test]
fn new_widget_has_root_only() {
    let t = TreeWidget::new("r", "Root Name");
    assert_eq!(t.root_id(), "r");
    assert_eq!(t.nodes().len(), 1);
    assert_eq!(t.get_node("r").unwrap().name, "Root Name");
    assert!(t.selected().is_none());
    assert!(t.selected_node().is_none());
}

#[test]
fn default_widget_uses_root_id() {
    let t = TreeWidget::default();
    assert_eq!(t.root_id(), "root");
    assert_eq!(t.get_node("root").unwrap().name, "Root");
}

#[test]
fn add_node_sets_depth_and_parent_link() {
    let t = sample();
    assert_eq!(t.get_node("src").unwrap().depth, 1);
    assert_eq!(t.get_node("main").unwrap().depth, 2);
    assert_eq!(t.get_node("root").unwrap().children, vec!["src", "readme"]);
    assert_eq!(t.get_node("src").unwrap().children, vec!["main"]);
}

#[test]
fn add_node_with_unknown_parent_keeps_depth_zero() {
    let mut t = TreeWidget::default();
    t.add_node("ghost", TreeNode::new("x", "x", false));
    assert_eq!(t.get_node("x").unwrap().depth, 0);
    assert!(t.get_node("root").unwrap().children.is_empty());
}

#[test]
fn remove_node_removes_descendants_and_parent_link() {
    let mut t = sample();
    t.remove_node("src");
    assert!(t.get_node("src").is_none());
    assert!(t.get_node("main").is_none());
    assert_eq!(t.get_node("root").unwrap().children, vec!["readme"]);
    t.remove_node("nope");
    assert_eq!(t.nodes().len(), 2);
}

#[test]
fn get_node_mut_allows_edit() {
    let mut t = sample();
    t.get_node_mut("readme").unwrap().name = "NOTES".into();
    assert_eq!(t.get_node("readme").unwrap().name, "NOTES");
    assert!(t.get_node_mut("zzz").is_none());
}

#[test]
fn select_and_deselect() {
    let mut t = sample();
    t.select("src".into());
    assert_eq!(t.selected(), Some("src"));
    assert_eq!(t.selected_node().unwrap().name, "src");
    t.select("unknown".into());
    assert_eq!(t.selected(), Some("src"));
    t.deselect();
    assert_eq!(t.selected(), None);
    assert!(t.selected_node().is_none());
}

#[test]
fn toggle_expand_collapse_node_flags() {
    let mut t = sample();
    t.toggle_node("src");
    assert!(t.get_node("src").unwrap().expanded);
    t.toggle_node("src");
    assert!(!t.get_node("src").unwrap().expanded);
    t.expand_node("src");
    assert!(t.get_node("src").unwrap().expanded);
    t.collapse_node("src");
    assert!(!t.get_node("src").unwrap().expanded);
    t.toggle_node("missing");
    t.expand_node("missing");
    t.collapse_node("missing");
}

#[test]
fn expand_all_only_dirs_and_collapse_all() {
    let mut t = sample();
    t.expand_all();
    assert!(t.get_node("root").unwrap().expanded);
    assert!(t.get_node("src").unwrap().expanded);
    assert!(!t.get_node("main").unwrap().expanded);
    t.collapse_all();
    assert!(t.nodes().values().all(|n| !n.expanded));
}

#[test]
fn display_text_has_indent_and_icon() {
    let mut t = sample();
    assert_eq!(t.get_display_text("root"), "▶ Project");
    assert_eq!(t.get_display_text("src"), "  ▶ src");
    assert_eq!(t.get_display_text("main"), "    • main.rs");
    t.expand_node("src");
    assert_eq!(t.get_display_text("src"), "  ▼ src");
    assert_eq!(t.get_display_text("nope"), "");
}

#[test]
fn visible_nodes_start_with_root() {
    let t = sample();
    assert_eq!(t.visible_nodes(), vec!["root"]);
    assert_eq!(t.visible_count(), 1);
}

#[test]
fn visible_nodes_grow_when_root_opened() {
    let mut t = sample();
    t.expand_node("root");
    let v = t.visible_nodes();
    assert_eq!(v.len(), 3);
    assert_eq!(v[0], "root");
    assert_eq!(t.visible_count(), 3);
}

#[test]
fn select_next_prev_move_selection_without_panicking() {
    let mut t = sample();
    t.expand_node("root");
    t.select_next();
    t.select_next();
    t.select_prev();
    assert_eq!(t.visible_count(), 3);
}

#[test]
fn setters_and_clear_reset_tree() {
    let mut t = sample();
    t.set_title("Files");
    t.set_show_borders(false);
    t.select("src".into());
    t.clear();
    assert_eq!(t.nodes().len(), 1);
    assert_eq!(t.get_node("root").unwrap().name, "Root");
    assert!(t.get_node("root").unwrap().children.is_empty());
    assert!(t.selected().is_none());
}
