use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Color;
use ratatui::Terminal;
use ricecoder_tui::tui::{
    Home, HomeState, HomeTheme, HomeView, ItemStatus, McpStatus, SessionSidebar, SidebarItem,
    SidebarSection, SidebarTheme,
};

fn rows(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[Position::new(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect()
}

fn item(label: &str, status: Option<ItemStatus>, secondary: Option<&str>) -> SidebarItem {
    SidebarItem {
        label: label.into(),
        status,
        secondary: secondary.map(str::to_string),
        selected: false,
    }
}

fn draw_sidebar(sidebar: &mut SessionSidebar, w: u16, h: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    let theme = SidebarTheme::default();
    term.draw(|f| {
        let area = f.area();
        sidebar.render(f, area, &theme)
    })
    .unwrap();
    term.backend().buffer().clone()
}

fn render_home(widget: HomeView<'_>, w: u16, h: u16) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    ratatui::widgets::Widget::render(widget, area, &mut buf);
    buf
}

fn find_char(buf: &Buffer, ch: &str) -> Option<(u16, u16)> {
    (0..buf.area.height)
        .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
        .find(|&(x, y)| buf[Position::new(x, y)].symbol() == ch)
}

#[test]
fn item_status_symbols_and_colors() {
    assert_eq!(ItemStatus::Connected.symbol(), "●");
    assert_eq!(ItemStatus::Disconnected.symbol(), "○");
    assert_eq!(ItemStatus::Error.symbol(), "✗");
    assert_eq!(ItemStatus::Pending.symbol(), "◐");
    assert_eq!(ItemStatus::Connected.color(), Color::Green);
    assert_eq!(ItemStatus::Disconnected.color(), Color::Gray);
    assert_eq!(ItemStatus::Error.color(), Color::Red);
    assert_eq!(ItemStatus::Pending.color(), Color::Yellow);
}

#[test]
fn sidebar_builder_setters_populate_sections() {
    let s = SessionSidebar::new()
        .with_width(33)
        .with_mcp_servers(vec![item("a", None, None)])
        .with_lsp_servers(vec![item("b", None, None), item("c", None, None)])
        .with_todos(vec![item("d", None, None)])
        .with_diffs(vec![item("e", None, None)]);
    assert_eq!(s.width, 33);
    assert_eq!(s.mcp_servers.len(), 1);
    assert_eq!(s.lsp_servers.len(), 2);
    assert_eq!(s.todos.len(), 1);
    assert_eq!(s.diffs.len(), 1);
    assert!(s.collapsed.is_empty());
    assert!(s.selected_section.is_none());
}

#[test]
fn sidebar_renders_sections_items_and_counts() {
    let mut sidebar = SessionSidebar::new()
        .with_mcp_servers(vec![
            item("github", Some(ItemStatus::Connected), Some("12 tools")),
            item("slack", Some(ItemStatus::Error), None),
        ])
        .with_lsp_servers(vec![item("rust-analyzer", Some(ItemStatus::Pending), None)])
        .with_todos(vec![item("write tests", None, None)])
        .with_diffs(vec![item("src/main.rs", None, Some("+4 -1"))]);
    sidebar.dismiss_getting_started();
    let buf = draw_sidebar(&mut sidebar, 40, 20);
    let text = rows(&buf).join("\n");
    assert!(text.contains("▾ MCP Servers (2)"));
    assert!(text.contains("● github 12 tools"));
    assert!(text.contains("✗ slack"));
    assert!(text.contains("▾ LSP (1)"));
    assert!(text.contains("◐ rust-analyzer"));
    assert!(text.contains("▾ Todos (1)"));
    assert!(text.contains("write tests"));
    assert!(text.contains("▾ Changes (1)"));
    assert!(text.contains("src/main.rs +4 -1"));
    assert!(!text.contains("Getting Started"));
    let (x, y) = find_char(&buf, "●").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Green);
    let (x, y) = find_char(&buf, "✗").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Red);
}

#[test]
fn sidebar_collapsed_section_hides_items_and_shows_arrow() {
    let mut sidebar = SessionSidebar::new().with_mcp_servers(vec![
        item("github", Some(ItemStatus::Connected), None),
        item("slack", None, None),
    ]);
    sidebar.dismiss_getting_started();
    sidebar.toggle_section(SidebarSection::Mcp);
    let text = rows(&draw_sidebar(&mut sidebar, 40, 10)).join("\n");
    assert!(text.contains("▸ MCP Servers (2)"));
    assert!(!text.contains("github"));
    sidebar.toggle_section(SidebarSection::Mcp);
    let text = rows(&draw_sidebar(&mut sidebar, 40, 10)).join("\n");
    assert!(text.contains("▾ MCP Servers (2)"));
    assert!(text.contains("github"));
}

#[test]
fn sidebar_shows_getting_started_until_dismissed() {
    let mut sidebar = SessionSidebar::new();
    let text = rows(&draw_sidebar(&mut sidebar, 40, 12)).join("\n");
    assert!(text.contains("Getting Started"));
    assert!(text.contains("Type a message to get started"));
    assert!(text.contains("Use ? for help"));
    assert!(text.contains("Ctrl+P for command palette"));
    sidebar.dismiss_getting_started();
    let text = rows(&draw_sidebar(&mut sidebar, 40, 12)).join("\n");
    assert!(!text.contains("Getting Started"));
}

#[test]
fn sidebar_getting_started_truncates_tips_to_available_height() {
    let mut sidebar = SessionSidebar::new();
    let text = rows(&draw_sidebar(&mut sidebar, 40, 4)).join("\n");
    assert!(text.contains("Getting Started"));
    assert!(!text.contains("Press Esc to dismiss"));
}

#[test]
fn sidebar_clips_items_to_available_height_and_skips_later_sections() {
    let many: Vec<SidebarItem> = (0..10)
        .map(|i| item(&format!("item{i}"), None, None))
        .collect();
    let mut sidebar = SessionSidebar::new()
        .with_mcp_servers(many)
        .with_todos(vec![item("later", None, None)]);
    sidebar.dismiss_getting_started();
    let text = rows(&draw_sidebar(&mut sidebar, 40, 4)).join("\n");
    assert!(text.contains("MCP Servers (10)"));
    assert!(text.contains("item0"));
    assert!(text.contains("item2"));
    assert!(!text.contains("item3"));
    assert!(!text.contains("Todos"));
}

#[test]
fn sidebar_draws_left_border() {
    let mut sidebar = SessionSidebar::new();
    sidebar.dismiss_getting_started();
    let buf = draw_sidebar(&mut sidebar, 20, 5);
    assert_eq!(buf[Position::new(0, 2)].symbol(), "│");
    assert_eq!(buf[Position::new(0, 2)].fg, Color::DarkGray);
}

#[test]
fn home_state_builders() {
    let state = HomeState::new()
        .with_directory("/proj")
        .with_mcp_status(McpStatus {
            total: 2,
            connected: 1,
            has_errors: true,
        })
        .with_first_time_user(false)
        .with_tips_hidden(false)
        .with_tip("Use /help");
    assert_eq!(state.directory, "/proj");
    assert!(state.mcp_status.has_errors);
    assert!(state.should_show_tips());
    assert_eq!(state.current_tip.as_deref(), Some("Use /help"));
    let hidden = state.clone().with_tips_hidden(true);
    assert!(!hidden.should_show_tips());
}

#[test]
fn mcp_status_display_variants() {
    assert_eq!(McpStatus::default().display_text(), "");
    assert!(!McpStatus::default().has_servers());
    let one = McpStatus {
        total: 2,
        connected: 1,
        has_errors: false,
    };
    assert_eq!(one.display_text(), "1 mcp server");
    assert!(one.has_servers());
    let none_connected = McpStatus {
        total: 2,
        connected: 0,
        has_errors: false,
    };
    assert_eq!(none_connected.display_text(), "0 mcp servers");
}

#[test]
fn home_theme_defaults() {
    let t = HomeTheme::default();
    assert_eq!(t.text, Color::White);
    assert_eq!(t.error, Color::Red);
    assert_eq!(t.success, Color::Green);
    assert_eq!(t.accent, Color::Cyan);
    assert_eq!(t.background, Color::Reset);
}

#[test]
fn home_view_renders_logo_footer_and_version() {
    let state = HomeState::new()
        .with_directory("/work/proj")
        .with_first_time_user(true);
    let mut state = state;
    state.version = "4.5.6".into();
    let buf = render_home(HomeView::new(&state), 100, 40);
    let text = rows(&buf).join("\n");
    assert!(text.contains("▓▓▓▓▓▓▓▓▓▓▓▓▓▓"));
    assert!(text.contains("/work/proj"));
    assert!(text.contains("v4.5.6"));
    assert!(!text.contains("mcp"));
    let (x, y) = find_char(&buf, "▓").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Cyan);
}

#[test]
fn home_view_custom_logo_and_theme() {
    let state = HomeState::new();
    let theme = HomeTheme {
        accent: Color::Magenta,
        ..HomeTheme::default()
    };
    let buf = render_home(
        HomeView::new(&state)
            .with_logo(vec!["RICE", "CODE"])
            .with_theme(theme),
        60,
        30,
    );
    let text = rows(&buf).join("\n");
    assert!(text.contains("RICE"));
    assert!(text.contains("CODE"));
    assert!(!text.contains("▓"));
    let (x, y) = find_char(&buf, "R").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Magenta);
}

#[test]
fn home_view_logo_is_horizontally_centered() {
    let state = HomeState::new();
    let buf = render_home(HomeView::new(&state).with_logo(vec!["XXXX"]), 40, 30);
    let (x, _) = find_char(&buf, "X").unwrap();
    assert_eq!(x, 1 + (38 - 4) / 2);
}

#[test]
fn home_view_logo_wider_than_area_is_clipped() {
    let state = HomeState::new();
    let buf = render_home(HomeView::new(&state).with_logo(vec!["ABCDEFGHIJ"]), 8, 30);
    let text = rows(&buf).join("\n");
    assert!(text.contains("ABCDEF"));
    assert!(!text.contains("GHIJ"));
}

#[test]
fn home_view_mcp_hint_connected() {
    let mut state = HomeState::new();
    state.mcp_status = McpStatus {
        total: 3,
        connected: 3,
        has_errors: false,
    };
    let buf = render_home(HomeView::new(&state), 100, 40);
    let text = rows(&buf).join("\n");
    assert!(text.contains("3 mcp servers"));
    assert!(text.contains("3 MCP"));
    assert!(text.contains("/status"));
    let (x, y) = find_char(&buf, "•").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Green);
}

#[test]
fn home_view_mcp_hint_errors() {
    let mut state = HomeState::new();
    state.mcp_status = McpStatus {
        total: 3,
        connected: 2,
        has_errors: true,
    };
    let buf = render_home(HomeView::new(&state), 100, 40);
    let text = rows(&buf).join("\n");
    assert!(text.contains("mcp errors ctrl+x s"));
    let (x, y) = find_char(&buf, "•").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Red);
    let (x, y) = find_char(&buf, "⊙").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Red);
}

#[test]
fn home_view_shows_tip_only_for_returning_users() {
    let mut state = HomeState::new().with_tip("Try ctrl+k for the palette");
    let text = rows(&render_home(HomeView::new(&state), 100, 40)).join("\n");
    assert!(!text.contains("Try ctrl+k"));

    state.is_first_time_user = false;
    let text = rows(&render_home(HomeView::new(&state), 100, 40)).join("\n");
    assert!(text.contains("Try ctrl+k for the palette"));

    state.tips_hidden = true;
    let text = rows(&render_home(HomeView::new(&state), 100, 40)).join("\n");
    assert!(!text.contains("Try ctrl+k"));
}

#[test]
fn home_component_state_management() {
    let mut home = Home::new();
    assert!(home.state().is_first_time_user);
    home.set_first_time_user(false);
    home.set_tip(Some("tip one".into()));
    home.update_directory("/new/dir".into());
    home.update_mcp_status(McpStatus {
        total: 1,
        connected: 1,
        has_errors: false,
    });
    home.state_mut().version = "0.0.1".into();
    assert!(home.state().should_show_tips());
    home.set_theme(HomeTheme {
        accent: Color::Blue,
        ..HomeTheme::default()
    });

    let area = Rect::new(0, 0, 100, 40);
    let mut buf = Buffer::empty(area);
    ratatui::widgets::Widget::render(home.widget(), area, &mut buf);
    let text = rows(&buf).join("\n");
    assert!(text.contains("tip one"));
    assert!(text.contains("/new/dir"));
    assert!(text.contains("v0.0.1"));
    assert!(text.contains("1 mcp server"));
    let (x, y) = find_char(&buf, "▓").unwrap();
    assert_eq!(buf[Position::new(x, y)].fg, Color::Blue);

    home.toggle_tips();
    assert!(home.state().tips_hidden);
    home.set_tip(None);
    let default_home = Home::default();
    assert!(default_home.state().current_tip.is_none());
    let with_state = Home::with_state(HomeState::new().with_directory("/x"));
    assert_eq!(with_state.state().directory, "/x");
}
