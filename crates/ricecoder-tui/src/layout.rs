//! Terminal layout management with responsive design and graceful degradation

use std::time::Instant;

/// Layout constraints compatible with ratatui
#[derive(Debug, Clone, Copy)]
pub struct Constraint {
    /// Constraint type
    pub constraint_type: ConstraintType,
    /// Value for the constraint
    pub value: u16,
}

/// Types of layout constraints
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintType {
    /// Percentage of available space
    Percentage,
    /// Fixed size in characters
    Fixed,
    /// Minimum size in characters
    Min,
    /// Maximum size in characters
    Max,
    /// Fill remaining space
    Fill,
}

impl Constraint {
    /// Create a constraint with a percentage
    pub fn percentage(percentage: u16) -> Self {
        Self {
            constraint_type: ConstraintType::Percentage,
            value: percentage.min(100),
        }
    }

    /// Create a constraint for fixed size
    pub fn fixed(size: u16) -> Self {
        Self {
            constraint_type: ConstraintType::Fixed,
            value: size,
        }
    }

    /// Create a constraint for minimum size
    pub fn min(size: u16) -> Self {
        Self {
            constraint_type: ConstraintType::Min,
            value: size,
        }
    }

    /// Create a constraint for maximum size
    pub fn max(size: u16) -> Self {
        Self {
            constraint_type: ConstraintType::Max,
            value: size,
        }
    }

    /// Create a constraint to fill remaining space
    pub fn fill(ratio: u16) -> Self {
        Self {
            constraint_type: ConstraintType::Fill,
            value: ratio.max(1),
        }
    }
}

/// Layout direction
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Horizontal layout
    Horizontal,
    /// Vertical layout
    Vertical,
}

/// Rect represents a rectangular area
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// X coordinate
    pub x: u16,
    /// Y coordinate
    pub y: u16,
    /// Width
    pub width: u16,
    /// Height
    pub height: u16,
}

impl Rect {
    /// Create a new rect
    pub const fn new(x: u16, y: u16, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Get the right edge
    pub const fn right(&self) -> u16 {
        self.x.saturating_add(self.width)
    }

    /// Get the bottom edge
    pub const fn bottom(&self) -> u16 {
        self.y.saturating_add(self.height)
    }

    /// Check if rect is empty
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Convert to ratatui Rect
    pub fn to_ratatui(&self) -> ratatui::layout::Rect {
        ratatui::layout::Rect::new(self.x, self.y, self.width, self.height)
    }
}

/// Layout manager with enhanced responsive capabilities
pub struct Layout {
    /// Terminal width
    pub width: u16,
    /// Terminal height
    pub height: u16,
    /// Previous layout areas for resize handling
    pub previous_areas: Option<LayoutAreas>,
    /// Last resize timestamp for performance tracking
    pub last_resize: Option<Instant>,
    /// Resize performance metrics
    pub resize_duration_ms: Option<u64>,
}

/// Layout areas for different UI components
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutAreas {
    /// Top bar area (Logo, Menu, Version)
    pub top_bar: Rect,
    /// Activity bar area (Left icons)
    pub activity_bar: Rect,
    /// Side panel area (Files/Git/etc) - Optional/Collapsible
    pub side_panel: Option<Rect>,
    /// Main content area (Chat/Editor)
    pub content: Rect,
    /// Bottom bar area (Context/Status)
    pub bottom_bar: Rect,
    /// Legacy fields to maintain compatibility during migration (will be deprecated)
    pub banner: Option<Rect>,
    pub sidebar: Option<Rect>,
    pub chat: Rect,
    pub input: Rect,
    pub status: Rect,
}

/// Layout configuration
#[derive(Debug, Clone)]
pub struct LayoutConfig {
    /// Banner height (0 to disable)
    pub banner_height: u16,
    /// Sidebar width (0 to disable)
    pub sidebar_width: u16,
    /// Whether sidebar is enabled
    pub sidebar_enabled: bool,
    /// Input area height
    pub input_height: u16,
    /// Minimum terminal width
    pub min_width: u16,
    /// Minimum terminal height
    pub min_height: u16,
    /// Minimum chat area width when sidebar is enabled
    pub min_chat_width: u16,
    /// Whether to auto-hide sidebar on narrow terminals
    pub auto_hide_sidebar: bool,
    /// Whether to reduce banner height on short terminals
    pub auto_reduce_banner: bool,
}

/// Layout degradation level for small terminals
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DegradationLevel {
    /// Full layout with all areas
    Full,
    /// Hide sidebar (width < 80)
    HideSidebar,
    /// Reduce banner height (height < 30)
    ReduceBanner,
    /// Minimum viable layout (height < 20)
    Minimal,
    /// Terminal too small to be usable
    TooSmall,
}

/// Scroll position adjustment for resize handling
#[derive(Debug, Clone, Copy)]
pub struct ScrollAdjustment {
    /// Height difference (positive = taller, negative = shorter)
    pub height_delta: i32,
    /// Whether to preserve bottom position (auto-scroll behavior)
    pub preserve_bottom: bool,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            banner_height: 7,
            sidebar_width: 25,
            sidebar_enabled: true,
            input_height: 3,
            min_width: 80,
            min_height: 24,
            min_chat_width: 20,
            auto_hide_sidebar: true,
            auto_reduce_banner: true,
        }
    }
}

impl Layout {
    /// Create a new layout
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            previous_areas: None,
            last_resize: None,
            resize_duration_ms: None,
        }
    }

    /// Update layout dimensions and preserve previous areas for resize handling
    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        self.last_resize = Some(Instant::now());
    }

    /// Get the last resize performance metrics
    pub fn get_resize_performance(&self) -> Option<u64> {
        self.resize_duration_ms
    }

    /// Check if resize performance meets the 16ms requirement
    pub fn meets_resize_performance_requirement(&self) -> bool {
        self.resize_duration_ms
            .map_or(true, |duration| duration <= 16)
    }

    /// Get the current degradation level based on terminal size
    pub fn degradation_level(&self, _config: &LayoutConfig) -> DegradationLevel {
        if self.width < 40 || self.height < 10 {
            DegradationLevel::TooSmall
        } else if self.height < 20 {
            DegradationLevel::Minimal
        } else if self.height < 30 {
            DegradationLevel::ReduceBanner
        } else if self.width < 80 {
            DegradationLevel::HideSidebar
        } else {
            DegradationLevel::Full
        }
    }

    /// Check if terminal size is valid (minimum 80x24)
    pub fn is_valid(&self) -> bool {
        self.width >= 80 && self.height >= 24
    }

    /// Check if terminal size meets minimum requirements
    pub fn meets_minimum(&self, config: &LayoutConfig) -> bool {
        self.width >= config.min_width && self.height >= config.min_height
    }

    /// Check if terminal is usable (not too small)
    pub fn is_usable(&self) -> bool {
        self.width >= 40 && self.height >= 10
    }

    /// Handle resize event and return updated areas with scroll position preservation
    /// Requirement 2.2: Recalculate layout within 16ms
    pub fn handle_resize(
        &mut self,
        new_width: u16,
        new_height: u16,
        config: &LayoutConfig,
    ) -> (LayoutAreas, Option<ScrollAdjustment>) {
        let start_time = Instant::now();
        let old_areas = self.previous_areas;

        // Update dimensions
        self.resize(new_width, new_height);

        // Calculate new areas
        let new_areas = self.calculate_areas(config);

        // Calculate scroll adjustment if we had previous areas
        let scroll_adjustment = if let Some(old) = old_areas {
            self.calculate_scroll_adjustment(&old, &new_areas)
        } else {
            None
        };

        // Store new areas as previous for next resize
        self.previous_areas = Some(new_areas);

        // Track resize performance (Requirement 2.2: within 16ms)
        let duration = start_time.elapsed();
        self.resize_duration_ms = Some(duration.as_millis() as u64);

        // Log performance warning if resize takes too long
        if duration.as_millis() > 16 {
            eprintln!(
                "Warning: Layout resize took {}ms (requirement: ≤16ms)",
                duration.as_millis()
            );
        }

        (new_areas, scroll_adjustment)
    }

    /// Calculate scroll position adjustment for resize
    fn calculate_scroll_adjustment(
        &self,
        old_areas: &LayoutAreas,
        new_areas: &LayoutAreas,
    ) -> Option<ScrollAdjustment> {
        // Calculate height difference in chat area
        let old_chat_height = old_areas.chat.height;
        let new_chat_height = new_areas.chat.height;

        if old_chat_height != new_chat_height {
            Some(ScrollAdjustment {
                height_delta: new_chat_height as i32 - old_chat_height as i32,
                preserve_bottom: true, // Keep scroll at bottom if user was at bottom
            })
        } else {
            None
        }
    }

    /// Get warning message for degraded layout
    pub fn get_degradation_warning(&self, config: &LayoutConfig) -> Option<String> {
        match self.degradation_level(config) {
            DegradationLevel::TooSmall => Some(format!(
                "Terminal too small ({}x{}). Minimum: 40x10",
                self.width, self.height
            )),
            DegradationLevel::Minimal => Some(format!(
                "Minimal layout active ({}x{}). Recommended: 80x24+",
                self.width, self.height
            )),
            DegradationLevel::ReduceBanner => {
                Some("Banner height reduced due to small terminal height".to_string())
            }
            DegradationLevel::HideSidebar => {
                Some("Sidebar hidden due to narrow terminal width".to_string())
            }
            DegradationLevel::Full => None,
        }
    }

    /// Calculate layout areas based on configuration
    pub fn calculate_areas(&self, config: &LayoutConfig) -> LayoutAreas {
        let degradation = self.degradation_level(config);
        self.calculate_areas_with_degradation(config, degradation)
    }

    /// Calculate layout areas with specific degradation level
    pub fn calculate_areas_with_degradation(
        &self,
        config: &LayoutConfig,
        degradation: DegradationLevel,
    ) -> LayoutAreas {
        let mut remaining_area = Rect::new(0, 0, self.width, self.height);

        // 1. Top Bar (Fixed height: 1)
        let top_bar_height = 1;
        let top_bar = Rect::new(
            remaining_area.x,
            remaining_area.y,
            remaining_area.width,
            top_bar_height,
        );
        remaining_area.y += top_bar_height;
        remaining_area.height = remaining_area.height.saturating_sub(top_bar_height);

        // 2. Bottom Bar (Fixed height: 1)
        let bottom_bar_height = 1;
        let bottom_bar = Rect::new(
            remaining_area.x,
            remaining_area.y + remaining_area.height.saturating_sub(bottom_bar_height),
            remaining_area.width,
            bottom_bar_height,
        );
        remaining_area.height = remaining_area.height.saturating_sub(bottom_bar_height);

        // 3. Activity Bar (Fixed width: 5)
        // Hide activity bar in minimal/too small modes
        let activity_bar_width = if degradation == DegradationLevel::TooSmall
            || degradation == DegradationLevel::Minimal
        {
            0
        } else {
            5
        };

        let activity_bar = Rect::new(
            remaining_area.x,
            remaining_area.y,
            activity_bar_width,
            remaining_area.height,
        );
        remaining_area.x += activity_bar_width;
        remaining_area.width = remaining_area.width.saturating_sub(activity_bar_width);

        // 4. Side Panel (Configurable width, usually 30)
        // Hide side panel if disabled or screen too narrow
        let show_side_panel = config.sidebar_enabled
            && degradation != DegradationLevel::TooSmall
            && degradation != DegradationLevel::Minimal
            && degradation != DegradationLevel::HideSidebar;

        let side_panel_width = if show_side_panel {
            config.sidebar_width
        } else {
            0
        };

        let side_panel = if side_panel_width > 0
            && remaining_area.width > side_panel_width + config.min_chat_width
        {
            let area = Rect::new(
                remaining_area.x,
                remaining_area.y,
                side_panel_width,
                remaining_area.height,
            );
            remaining_area.x += side_panel_width;
            remaining_area.width = remaining_area.width.saturating_sub(side_panel_width);
            Some(area)
        } else {
            None
        };

        // 5. Content Area (Remaining space)
        let content = remaining_area;

        // Map to legacy fields for compatibility
        // Legacy banner maps to top_bar (conceptually different but keeps code compiling)
        // Legacy sidebar maps to side_panel
        // Legacy chat maps to content
        // Legacy status maps to bottom_bar
        // Legacy input needs to be derived from content area (bottom of content)

        let input_height = config.input_height.min(content.height / 2).max(1);
        let input = Rect::new(
            content.x,
            content.y + content.height.saturating_sub(input_height),
            content.width,
            input_height,
        );

        // Adjust chat to exclude input
        let chat = Rect::new(
            content.x,
            content.y,
            content.width,
            content.height.saturating_sub(input_height),
        );

        LayoutAreas {
            top_bar,
            activity_bar,
            side_panel,
            content,
            bottom_bar,
            // Legacy mapping
            banner: Some(top_bar),
            sidebar: side_panel,
            chat,
            input,
            status: bottom_bar,
        }
    }

    /// Get the main content area (legacy method)
    pub fn content_area(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height.saturating_sub(3))
    }

    /// Get the input area (legacy method)
    pub fn input_area(&self) -> Rect {
        let input_height = 3;
        let y = self.height.saturating_sub(input_height);
        Rect::new(0, y, self.width, input_height)
    }

    /// Split a rect vertically with enhanced constraint handling
    pub fn split_vertical(&self, rect: Rect, constraints: &[Constraint]) -> Vec<Rect> {
        if constraints.is_empty() {
            return vec![rect];
        }

        let mut rects = Vec::new();
        let mut y = rect.y;
        let mut remaining_height = rect.height;

        // First pass: handle fixed and minimum constraints
        let mut flexible_constraints = Vec::new();
        let mut total_flexible_ratio = 0u32;

        for (i, constraint) in constraints.iter().enumerate() {
            match constraint.constraint_type {
                ConstraintType::Fixed => {
                    let height = constraint.value.min(remaining_height);
                    rects.push(Rect::new(rect.x, y, rect.width, height));
                    y = y.saturating_add(height);
                    remaining_height = remaining_height.saturating_sub(height);
                }
                ConstraintType::Min => {
                    let height = constraint.value.min(remaining_height);
                    rects.push(Rect::new(rect.x, y, rect.width, height));
                    y = y.saturating_add(height);
                    remaining_height = remaining_height.saturating_sub(height);
                }
                ConstraintType::Percentage => {
                    let height = (rect.height as u32 * constraint.value as u32 / 100) as u16;
                    let height = height.min(remaining_height);
                    rects.push(Rect::new(rect.x, y, rect.width, height));
                    y = y.saturating_add(height);
                    remaining_height = remaining_height.saturating_sub(height);
                }
                ConstraintType::Max => {
                    // Handle max constraints in flexible pass
                    flexible_constraints.push((i, constraint));
                    total_flexible_ratio += constraint.value as u32;
                    rects.push(Rect::new(0, 0, 0, 0)); // Placeholder
                }
                ConstraintType::Fill => {
                    flexible_constraints.push((i, constraint));
                    total_flexible_ratio += constraint.value as u32;
                    rects.push(Rect::new(0, 0, 0, 0)); // Placeholder
                }
            }
        }

        // Second pass: handle flexible constraints
        for (i, constraint) in flexible_constraints {
            let height = if total_flexible_ratio > 0 {
                (remaining_height as u32 * constraint.value as u32 / total_flexible_ratio) as u16
            } else {
                0
            };

            let final_height = match constraint.constraint_type {
                ConstraintType::Max => height.min(constraint.value),
                _ => height,
            };

            rects[i] = Rect::new(rect.x, y, rect.width, final_height);
            y = y.saturating_add(final_height);
        }

        rects
    }

    /// Split a rect horizontally with enhanced constraint handling
    pub fn split_horizontal(&self, rect: Rect, constraints: &[Constraint]) -> Vec<Rect> {
        if constraints.is_empty() {
            return vec![rect];
        }

        let mut rects = Vec::new();
        let mut x = rect.x;
        let mut remaining_width = rect.width;

        // First pass: handle fixed and minimum constraints
        let mut flexible_constraints = Vec::new();
        let mut total_flexible_ratio = 0u32;

        for (i, constraint) in constraints.iter().enumerate() {
            match constraint.constraint_type {
                ConstraintType::Fixed => {
                    let width = constraint.value.min(remaining_width);
                    rects.push(Rect::new(x, rect.y, width, rect.height));
                    x = x.saturating_add(width);
                    remaining_width = remaining_width.saturating_sub(width);
                }
                ConstraintType::Min => {
                    let width = constraint.value.min(remaining_width);
                    rects.push(Rect::new(x, rect.y, width, rect.height));
                    x = x.saturating_add(width);
                    remaining_width = remaining_width.saturating_sub(width);
                }
                ConstraintType::Percentage => {
                    let width = (rect.width as u32 * constraint.value as u32 / 100) as u16;
                    let width = width.min(remaining_width);
                    rects.push(Rect::new(x, rect.y, width, rect.height));
                    x = x.saturating_add(width);
                    remaining_width = remaining_width.saturating_sub(width);
                }
                ConstraintType::Max => {
                    // Handle max constraints in flexible pass
                    flexible_constraints.push((i, constraint));
                    total_flexible_ratio += constraint.value as u32;
                    rects.push(Rect::new(0, 0, 0, 0)); // Placeholder
                }
                ConstraintType::Fill => {
                    flexible_constraints.push((i, constraint));
                    total_flexible_ratio += constraint.value as u32;
                    rects.push(Rect::new(0, 0, 0, 0)); // Placeholder
                }
            }
        }

        // Second pass: handle flexible constraints
        for (i, constraint) in flexible_constraints {
            let width = if total_flexible_ratio > 0 {
                (remaining_width as u32 * constraint.value as u32 / total_flexible_ratio) as u16
            } else {
                0
            };

            let final_width = match constraint.constraint_type {
                ConstraintType::Max => width.min(constraint.value),
                _ => width,
            };

            rects[i] = Rect::new(x, rect.y, final_width, rect.height);
            x = x.saturating_add(final_width);
        }

        rects
    }

    /// Validate that layout areas don't overlap and fit within terminal bounds
    pub fn validate_areas(&self, areas: &LayoutAreas) -> Result<(), String> {
        let terminal_rect = Rect::new(0, 0, self.width, self.height);

        // Check each area fits within terminal bounds
        if let Some(banner) = areas.banner {
            if !self.rect_fits_within(&banner, &terminal_rect) {
                return Err(format!(
                    "Banner area {:?} exceeds terminal bounds {:?}",
                    banner, terminal_rect
                ));
            }
        }

        if let Some(sidebar) = areas.sidebar {
            if !self.rect_fits_within(&sidebar, &terminal_rect) {
                return Err(format!(
                    "Sidebar area {:?} exceeds terminal bounds {:?}",
                    sidebar, terminal_rect
                ));
            }
        }

        if !self.rect_fits_within(&areas.chat, &terminal_rect) {
            return Err(format!(
                "Chat area {:?} exceeds terminal bounds {:?}",
                areas.chat, terminal_rect
            ));
        }

        if !self.rect_fits_within(&areas.input, &terminal_rect) {
            return Err(format!(
                "Input area {:?} exceeds terminal bounds {:?}",
                areas.input, terminal_rect
            ));
        }

        if !self.rect_fits_within(&areas.status, &terminal_rect) {
            return Err(format!(
                "Status area {:?} exceeds terminal bounds {:?}",
                areas.status, terminal_rect
            ));
        }

        // Check for overlaps between areas
        let mut all_areas = Vec::new();
        if let Some(banner) = areas.banner {
            all_areas.push(("banner", banner));
        }
        if let Some(sidebar) = areas.sidebar {
            all_areas.push(("sidebar", sidebar));
        }
        all_areas.push(("chat", areas.chat));
        all_areas.push(("input", areas.input));
        all_areas.push(("status", areas.status));

        for i in 0..all_areas.len() {
            for j in (i + 1)..all_areas.len() {
                let (name1, rect1) = all_areas[i];
                let (name2, rect2) = all_areas[j];
                if self.rects_overlap(&rect1, &rect2) {
                    return Err(format!(
                        "Areas {} and {} overlap: {:?} and {:?}",
                        name1, name2, rect1, rect2
                    ));
                }
            }
        }

        Ok(())
    }

    /// Check if a rect fits within another rect
    fn rect_fits_within(&self, inner: &Rect, outer: &Rect) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.right() <= outer.right()
            && inner.bottom() <= outer.bottom()
    }

    /// Check if two rects overlap
    fn rects_overlap(&self, rect1: &Rect, rect2: &Rect) -> bool {
        !(rect1.right() <= rect2.x
            || rect2.right() <= rect1.x
            || rect1.bottom() <= rect2.y
            || rect2.bottom() <= rect1.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn areas_for(width: u16, height: u16) -> LayoutAreas {
        Layout::new(width, height).calculate_areas(&LayoutConfig::default())
    }

    #[test]
    fn constraint_constructors_clamp_values() {
        assert_eq!(Constraint::percentage(150).value, 100);
        assert_eq!(
            Constraint::percentage(40).constraint_type,
            ConstraintType::Percentage
        );
        assert_eq!(Constraint::fixed(7).constraint_type, ConstraintType::Fixed);
        assert_eq!(Constraint::min(3).value, 3);
        assert_eq!(Constraint::min(3).constraint_type, ConstraintType::Min);
        assert_eq!(Constraint::max(9).constraint_type, ConstraintType::Max);
        assert_eq!(Constraint::fill(0).value, 1);
        assert_eq!(Constraint::fill(4).value, 4);
        assert_eq!(Constraint::fill(4).constraint_type, ConstraintType::Fill);
    }

    #[test]
    fn rect_edges_emptiness_and_ratatui_conversion() {
        let r = Rect::new(2, 3, 10, 4);
        assert_eq!(r.right(), 12);
        assert_eq!(r.bottom(), 7);
        assert!(!r.is_empty());
        assert!(Rect::new(0, 0, 0, 5).is_empty());
        assert!(Rect::new(0, 0, 5, 0).is_empty());
        assert_eq!(
            Rect::new(u16::MAX - 1, u16::MAX - 1, 5, 5).right(),
            u16::MAX
        );
        assert_eq!(
            Rect::new(u16::MAX - 1, u16::MAX - 1, 5, 5).bottom(),
            u16::MAX
        );
        let rr = r.to_ratatui();
        assert_eq!((rr.x, rr.y, rr.width, rr.height), (2, 3, 10, 4));
    }

    #[test]
    fn layout_config_defaults() {
        let c = LayoutConfig::default();
        assert_eq!(c.banner_height, 7);
        assert_eq!(c.sidebar_width, 25);
        assert!(c.sidebar_enabled);
        assert_eq!(c.input_height, 3);
        assert_eq!((c.min_width, c.min_height, c.min_chat_width), (80, 24, 20));
        assert!(c.auto_hide_sidebar && c.auto_reduce_banner);
    }

    #[test]
    fn degradation_levels_by_size() {
        let cfg = LayoutConfig::default();
        let level = |w, h| Layout::new(w, h).degradation_level(&cfg);
        assert_eq!(level(30, 50), DegradationLevel::TooSmall);
        assert_eq!(level(100, 8), DegradationLevel::TooSmall);
        assert_eq!(level(100, 15), DegradationLevel::Minimal);
        assert_eq!(level(100, 25), DegradationLevel::ReduceBanner);
        assert_eq!(level(60, 40), DegradationLevel::HideSidebar);
        assert_eq!(level(100, 40), DegradationLevel::Full);
    }

    #[test]
    fn size_predicates() {
        let cfg = LayoutConfig::default();
        let big = Layout::new(80, 24);
        assert!(big.is_valid() && big.meets_minimum(&cfg) && big.is_usable());
        let mid = Layout::new(79, 24);
        assert!(!mid.is_valid() && !mid.meets_minimum(&cfg) && mid.is_usable());
        let small = Layout::new(39, 10);
        assert!(!small.is_usable());
        assert!(Layout::new(40, 10).is_usable());
    }

    #[test]
    fn degradation_warnings() {
        let cfg = LayoutConfig::default();
        assert_eq!(Layout::new(100, 40).get_degradation_warning(&cfg), None);
        let w = Layout::new(30, 8).get_degradation_warning(&cfg).unwrap();
        assert_eq!(w, "Terminal too small (30x8). Minimum: 40x10");
        let w = Layout::new(100, 15).get_degradation_warning(&cfg).unwrap();
        assert_eq!(w, "Minimal layout active (100x15). Recommended: 80x24+");
        let w = Layout::new(100, 25).get_degradation_warning(&cfg).unwrap();
        assert!(w.contains("Banner height reduced"));
        let w = Layout::new(60, 40).get_degradation_warning(&cfg).unwrap();
        assert!(w.contains("Sidebar hidden"));
    }

    #[test]
    fn full_layout_areas_are_exact() {
        let a = areas_for(100, 40);
        assert_eq!(a.top_bar, Rect::new(0, 0, 100, 1));
        assert_eq!(a.bottom_bar, Rect::new(0, 39, 100, 1));
        assert_eq!(a.activity_bar, Rect::new(0, 1, 5, 38));
        assert_eq!(a.side_panel, Some(Rect::new(5, 1, 25, 38)));
        assert_eq!(a.content, Rect::new(30, 1, 70, 38));
        assert_eq!(a.chat, Rect::new(30, 1, 70, 35));
        assert_eq!(a.input, Rect::new(30, 36, 70, 3));
        assert_eq!(a.banner, Some(a.top_bar));
        assert_eq!(a.sidebar, a.side_panel);
        assert_eq!(a.status, a.bottom_bar);
        assert!(Layout::new(100, 40).validate_areas(&a).is_ok());
    }

    #[test]
    fn degraded_layouts_drop_panels() {
        let narrow = areas_for(60, 40);
        assert_eq!(narrow.activity_bar.width, 5);
        assert_eq!(narrow.side_panel, None);
        assert_eq!(narrow.content, Rect::new(5, 1, 55, 38));

        let minimal = areas_for(100, 15);
        assert_eq!(minimal.activity_bar.width, 0);
        assert_eq!(minimal.side_panel, None);
        assert_eq!(minimal.content.x, 0);

        let tiny = areas_for(30, 8);
        assert_eq!(tiny.activity_bar.width, 0);
        assert_eq!(tiny.side_panel, None);
        assert!(Layout::new(30, 8).validate_areas(&tiny).is_ok());
    }

    #[test]
    fn config_controls_side_panel_and_input() {
        let layout = Layout::new(100, 40);
        let cfg = LayoutConfig {
            sidebar_enabled: false,
            ..LayoutConfig::default()
        };
        assert_eq!(layout.calculate_areas(&cfg).side_panel, None);

        let cfg = LayoutConfig {
            sidebar_width: 80,
            ..LayoutConfig::default()
        };
        assert_eq!(layout.calculate_areas(&cfg).side_panel, None);

        let cfg = LayoutConfig {
            input_height: 0,
            ..LayoutConfig::default()
        };
        assert_eq!(layout.calculate_areas(&cfg).input.height, 1);

        let cfg = LayoutConfig {
            input_height: 100,
            ..LayoutConfig::default()
        };
        let a = layout.calculate_areas(&cfg);
        assert_eq!(a.input.height, 19);
        assert_eq!(a.chat.height, 19);

        let forced = layout.calculate_areas_with_degradation(
            &LayoutConfig::default(),
            DegradationLevel::HideSidebar,
        );
        assert_eq!(forced.side_panel, None);
    }

    #[test]
    fn legacy_areas() {
        let l = Layout::new(80, 24);
        assert_eq!(l.content_area(), Rect::new(0, 0, 80, 21));
        assert_eq!(l.input_area(), Rect::new(0, 21, 80, 3));
        let l = Layout::new(80, 2);
        assert_eq!(l.content_area(), Rect::new(0, 0, 80, 0));
        assert_eq!(l.input_area(), Rect::new(0, 0, 80, 3));
    }

    #[test]
    fn handle_resize_reports_scroll_adjustment() {
        let cfg = LayoutConfig::default();
        let mut l = Layout::new(100, 40);
        assert!(l.get_resize_performance().is_none());
        let (areas, adj) = l.handle_resize(100, 40, &cfg);
        assert!(adj.is_none());
        assert_eq!(l.previous_areas, Some(areas));
        assert!(l.last_resize.is_some());
        assert!(l.get_resize_performance().is_some());

        let (areas, adj) = l.handle_resize(100, 50, &cfg);
        assert_eq!(areas.chat.height, 45);
        let adj = adj.unwrap();
        assert_eq!(adj.height_delta, 10);
        assert!(adj.preserve_bottom);

        let (_, adj) = l.handle_resize(120, 50, &cfg);
        assert!(adj.is_none());

        let (_, adj) = l.handle_resize(120, 30, &cfg);
        assert_eq!(adj.unwrap().height_delta, -20);
    }

    #[test]
    fn resize_performance_requirement() {
        let mut l = Layout::new(80, 24);
        assert!(l.meets_resize_performance_requirement());
        l.resize_duration_ms = Some(16);
        assert!(l.meets_resize_performance_requirement());
        l.resize_duration_ms = Some(17);
        assert!(!l.meets_resize_performance_requirement());
        l.resize(10, 12);
        assert_eq!((l.width, l.height), (10, 12));
    }

    #[test]
    fn split_vertical_handles_each_constraint() {
        let l = Layout::new(10, 100);
        let r = Rect::new(0, 0, 10, 100);
        assert_eq!(l.split_vertical(r, &[]), vec![r]);

        let parts = l.split_vertical(
            r,
            &[
                Constraint::fixed(10),
                Constraint::percentage(50),
                Constraint::fill(1),
            ],
        );
        assert_eq!(
            parts,
            vec![
                Rect::new(0, 0, 10, 10),
                Rect::new(0, 10, 10, 50),
                Rect::new(0, 60, 10, 40)
            ]
        );

        let parts = l.split_vertical(
            Rect::new(0, 0, 10, 40),
            &[Constraint::fill(1), Constraint::fill(3)],
        );
        assert_eq!(parts[0], Rect::new(0, 0, 10, 10));
        assert_eq!(parts[1], Rect::new(0, 10, 10, 30));

        let parts = l.split_vertical(
            Rect::new(0, 0, 10, 20),
            &[Constraint::fixed(30), Constraint::min(5)],
        );
        assert_eq!(parts[0].height, 20);
        assert_eq!(parts[1].height, 0);

        let parts = l.split_vertical(Rect::new(0, 0, 10, 40), &[Constraint::max(5)]);
        assert_eq!(parts[0].height, 5);

        let parts = l.split_vertical(Rect::new(0, 0, 10, 40), &[Constraint::min(8)]);
        assert_eq!(parts[0], Rect::new(0, 0, 10, 8));
    }

    #[test]
    fn split_horizontal_handles_each_constraint() {
        let l = Layout::new(100, 10);
        let r = Rect::new(0, 0, 100, 10);
        assert_eq!(l.split_horizontal(r, &[]), vec![r]);

        let parts = l.split_horizontal(
            r,
            &[
                Constraint::fixed(10),
                Constraint::percentage(50),
                Constraint::fill(1),
            ],
        );
        assert_eq!(
            parts,
            vec![
                Rect::new(0, 0, 10, 10),
                Rect::new(10, 0, 50, 10),
                Rect::new(60, 0, 40, 10)
            ]
        );

        let parts = l.split_horizontal(
            Rect::new(0, 0, 40, 10),
            &[Constraint::fill(1), Constraint::fill(3)],
        );
        assert_eq!(parts[0], Rect::new(0, 0, 10, 10));
        assert_eq!(parts[1], Rect::new(10, 0, 30, 10));

        let parts = l.split_horizontal(
            Rect::new(5, 0, 20, 10),
            &[Constraint::fixed(30), Constraint::min(5)],
        );
        assert_eq!(parts[0], Rect::new(5, 0, 20, 10));
        assert_eq!(parts[1].width, 0);

        let parts = l.split_horizontal(Rect::new(0, 0, 40, 10), &[Constraint::max(5)]);
        assert_eq!(parts[0].width, 5);

        let parts = l.split_horizontal(Rect::new(0, 0, 40, 10), &[Constraint::min(8)]);
        assert_eq!(parts[0].width, 8);
    }

    #[test]
    fn validate_areas_detects_overflow_and_overlap() {
        let l = Layout::new(100, 40);
        let good = l.calculate_areas(&LayoutConfig::default());

        let mut a = good;
        a.banner = Some(Rect::new(0, 0, 101, 1));
        assert!(l.validate_areas(&a).unwrap_err().starts_with("Banner area"));

        let mut a = good;
        a.sidebar = Some(Rect::new(90, 0, 20, 5));
        assert!(l
            .validate_areas(&a)
            .unwrap_err()
            .starts_with("Sidebar area"));

        let mut a = good;
        a.chat = Rect::new(0, 0, 100, 41);
        assert!(l.validate_areas(&a).unwrap_err().starts_with("Chat area"));

        let mut a = good;
        a.input = Rect::new(0, 38, 100, 5);
        assert!(l.validate_areas(&a).unwrap_err().starts_with("Input area"));

        let mut a = good;
        a.status = Rect::new(0, 40, 100, 1);
        assert!(l.validate_areas(&a).unwrap_err().starts_with("Status area"));

        let mut a = good;
        a.banner = None;
        a.sidebar = None;
        a.input = a.chat;
        let err = l.validate_areas(&a).unwrap_err();
        assert!(err.starts_with("Areas chat and input overlap"), "{err}");
    }
}
