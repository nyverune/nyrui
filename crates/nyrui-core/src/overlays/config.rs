//! Overlay identity and modal configuration types (**RFC-0001 §9.2**).

use crate::layout::{Alignment, Constraint, Rect, SizeConstraints};

use std::fmt;
use std::num::NonZeroU64;

/// Unique monotonic identifier referencing an overlay instance managed by
/// [`super::OverlayManager`] (**RFC-0001 §9.2**).
///
/// Returned by [`super::OverlayHandle::open_modal`] and passed to
/// [`super::OverlayHandle::close`] to dismiss the overlay. `OverlayId` uses a
/// [`NonZeroU64`] so `Option<OverlayId>` benefits from niche optimization (8 bytes).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct OverlayId(NonZeroU64);

impl OverlayId {
    /// Creates an [`OverlayId`] from a non-zero raw integer identifier.
    #[inline]
    #[must_use]
    pub const fn new(raw: NonZeroU64) -> Self {
        Self(raw)
    }

    /// Returns the underlying non-zero `u64` value.
    #[inline]
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for OverlayId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OverlayId({})", self.0)
    }
}

/// Configuration options governing modal and floating overlay behavior (**RFC-0001 §9.2**).
///
/// By default, [`ModalConfig::new`] creates a standard blocking modal dialog:
/// - `trap_focus: true` — pushes a new [`FocusContext`](crate::focus::FocusContext) onto the
///   focus stack, confining `Tab` / `Shift+Tab` traversal to the modal subtree and restoring
///   prior focus on close.
/// - `close_on_escape: true` — pressing `Escape` dismisses the topmost overlay unless a
///   component inside the overlay consumes the event first.
/// - `backdrop: true` — blocks mouse hit-testing from falling through to underlying overlays
///   or the main application view.
/// - `close_on_backdrop_click: false` — clicking outside the modal bounds does not auto-close
///   unless opted in.
/// - `clear_background: true` — renders [`ratatui::widgets::Clear`] over the overlay's
///   computed [`Rect`] before drawing its subtree.
/// - `auto_focus: false` — leaves initial focus unset until `Tab` or explicit focus unless
///   opted in.
///
/// Use [`ModalConfig::floating`] for non-blocking floating layers such as toasts or tooltips.
///
/// # Example
///
/// ```rust
/// use nyrui_core::layout::{Alignment, Constraint};
/// use nyrui_core::overlays::ModalConfig;
///
/// let config = ModalConfig::new()
///     .trap_focus(true)
///     .close_on_escape(true)
///     .backdrop(true)
///     .width(Constraint::Length(40))
///     .height(Constraint::Length(10))
///     .alignment(Alignment::CENTER);
///
/// assert!(config.trap_focus);
/// assert!(config.close_on_escape);
/// assert!(config.backdrop);
/// ```
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct ModalConfig {
    /// Whether opening this overlay pushes a [`FocusContext`](crate::focus::FocusContext)
    /// trapping `Tab` / `Shift+Tab` traversal inside the overlay subtree.
    pub trap_focus: bool,
    /// Whether pressing `Escape` closes this overlay when it is the topmost active overlay
    /// and no inner handler consumes the event.
    pub close_on_escape: bool,
    /// Whether this overlay has a blocking backdrop preventing mouse hit-testing on
    /// underlying overlays and the main application view.
    pub backdrop: bool,
    /// Whether mouse clicks outside this overlay's bounds (on its blocking backdrop)
    /// automatically close the overlay when `backdrop == true`.
    pub close_on_backdrop_click: bool,
    /// Whether [`ratatui::widgets::Clear`] is rendered over the overlay's computed [`Rect`]
    /// prior to drawing the overlay subtree.
    pub clear_background: bool,
    /// Whether opening a focus-trapping overlay immediately focuses its first focusable node.
    pub auto_focus: bool,
    /// Optional size constraints evaluated against the terminal viewport when laying out the
    /// overlay root. When `None`, the overlay root receives the full viewport and may size
    /// itself via a [`Container`](crate::layout::Container).
    pub size: Option<SizeConstraints>,
    /// Alignment used to position the overlay box inside the viewport when `size` is set.
    pub alignment: Alignment,
    /// Optional explicit screen [`Rect`] overriding viewport sizing and alignment (e.g. for
    /// anchored dropdowns or popovers).
    pub area: Option<Rect>,
}

impl Default for ModalConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ModalConfig {
    /// Creates a default modal configuration (`trap_focus: true`, `close_on_escape: true`,
    /// `backdrop: true`, `clear_background: true`).
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            trap_focus: true,
            close_on_escape: true,
            backdrop: true,
            close_on_backdrop_click: false,
            clear_background: true,
            auto_focus: false,
            size: None,
            alignment: Alignment::CENTER,
            area: None,
        }
    }

    /// Creates a non-blocking floating overlay configuration suitable for toasts, tooltips,
    /// and status banners (`trap_focus: false`, `close_on_escape: false`, `backdrop: false`,
    /// `clear_background: true`).
    #[inline]
    #[must_use]
    pub const fn floating() -> Self {
        Self {
            trap_focus: false,
            close_on_escape: false,
            backdrop: false,
            close_on_backdrop_click: false,
            clear_background: true,
            auto_focus: false,
            size: None,
            alignment: Alignment::TOP_LEFT,
            area: None,
        }
    }

    /// Configures whether keyboard focus is trapped inside this overlay's subtree.
    #[inline]
    #[must_use]
    pub const fn trap_focus(mut self, trap_focus: bool) -> Self {
        self.trap_focus = trap_focus;
        self
    }

    /// Configures whether pressing `Escape` automatically closes this overlay when topmost.
    #[inline]
    #[must_use]
    pub const fn close_on_escape(mut self, close_on_escape: bool) -> Self {
        self.close_on_escape = close_on_escape;
        self
    }

    /// Configures whether this overlay blocks mouse hit-testing on underlying layers.
    #[inline]
    #[must_use]
    pub const fn backdrop(mut self, backdrop: bool) -> Self {
        self.backdrop = backdrop;
        self
    }

    /// Configures whether clicking outside the overlay closes it when `backdrop` is enabled.
    #[inline]
    #[must_use]
    pub const fn close_on_backdrop_click(mut self, close: bool) -> Self {
        self.close_on_backdrop_click = close;
        self
    }

    /// Configures whether [`ratatui::widgets::Clear`] is rendered over the overlay's [`Rect`]
    /// before drawing its subtree.
    #[inline]
    #[must_use]
    pub const fn clear_background(mut self, clear_background: bool) -> Self {
        self.clear_background = clear_background;
        self
    }

    /// Configures whether opening a focus-trapping overlay immediately focuses its first
    /// focusable descendant.
    #[inline]
    #[must_use]
    pub const fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;
        self
    }

    /// Sets explicit [`SizeConstraints`] for positioning this overlay within the viewport.
    #[inline]
    #[must_use]
    pub const fn size(mut self, size: SizeConstraints) -> Self {
        self.size = Some(size);
        self
    }

    /// Sets the preferred horizontal [`Constraint`] for this overlay.
    #[inline]
    #[must_use]
    pub const fn width(mut self, constraint: Constraint) -> Self {
        let current = match self.size {
            Some(s) => s,
            None => SizeConstraints::new(),
        };
        self.size = Some(current.width(constraint));
        self
    }

    /// Sets the preferred vertical [`Constraint`] for this overlay.
    #[inline]
    #[must_use]
    pub const fn height(mut self, constraint: Constraint) -> Self {
        let current = match self.size {
            Some(s) => s,
            None => SizeConstraints::new(),
        };
        self.size = Some(current.height(constraint));
        self
    }

    /// Sets the minimum width clamp in terminal columns.
    #[inline]
    #[must_use]
    pub const fn min_width(mut self, min: u16) -> Self {
        let current = match self.size {
            Some(s) => s,
            None => SizeConstraints::new(),
        };
        self.size = Some(current.min_width(min));
        self
    }

    /// Sets the maximum width clamp in terminal columns.
    #[inline]
    #[must_use]
    pub const fn max_width(mut self, max: u16) -> Self {
        let current = match self.size {
            Some(s) => s,
            None => SizeConstraints::new(),
        };
        self.size = Some(current.max_width(max));
        self
    }

    /// Sets the minimum height clamp in terminal rows.
    #[inline]
    #[must_use]
    pub const fn min_height(mut self, min: u16) -> Self {
        let current = match self.size {
            Some(s) => s,
            None => SizeConstraints::new(),
        };
        self.size = Some(current.min_height(min));
        self
    }

    /// Sets the maximum height clamp in terminal rows.
    #[inline]
    #[must_use]
    pub const fn max_height(mut self, max: u16) -> Self {
        let current = match self.size {
            Some(s) => s,
            None => SizeConstraints::new(),
        };
        self.size = Some(current.max_height(max));
        self
    }

    /// Sets the [`Alignment`] used to position this overlay within the viewport when `size`
    /// is specified.
    #[inline]
    #[must_use]
    pub const fn alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets an explicit screen [`Rect`] overriding viewport sizing and alignment.
    #[inline]
    #[must_use]
    pub const fn area(mut self, area: Rect) -> Self {
        self.area = Some(area);
        self
    }

    /// Returns `true` if this configuration specifies explicit bounds via `area` or `size`.
    #[inline]
    #[must_use]
    pub const fn has_explicit_bounds(&self) -> bool {
        self.area.is_some() || self.size.is_some()
    }

    /// Computes the layout [`Rect`] allocated to this overlay root within `viewport`.
    ///
    /// - If `area` is set, returns `area.intersection(viewport)`.
    /// - Otherwise, if `size` is set, resolves `(width, height)` against `viewport` and
    ///   positions the box using `alignment`.
    /// - Otherwise, returns `viewport` unchanged so the overlay's own root (e.g. a
    ///   [`Container`](crate::layout::Container)) determines its placement.
    #[must_use]
    pub fn resolve_rect(&self, viewport: Rect) -> Rect {
        if let Some(area) = self.area {
            return area.intersection(viewport);
        }
        if let Some(size) = self.size {
            let (width, height) = size.resolve(viewport);
            return self.alignment.align_rect(viewport, width, height);
        }
        viewport
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_id_niche_and_display() {
        use std::mem::size_of;
        assert_eq!(size_of::<OverlayId>(), 8);
        assert_eq!(size_of::<Option<OverlayId>>(), 8);

        let id = OverlayId::new(NonZeroU64::new(7).expect("non-zero"));
        assert_eq!(id.get(), 7);
        assert_eq!(format!("{id}"), "OverlayId(7)");
    }

    #[test]
    fn modal_config_defaults_and_presets() {
        let modal = ModalConfig::new();
        assert!(modal.trap_focus);
        assert!(modal.close_on_escape);
        assert!(modal.backdrop);
        assert!(!modal.close_on_backdrop_click);
        assert!(modal.clear_background);
        assert!(!modal.auto_focus);
        assert_eq!(modal.alignment, Alignment::CENTER);
        assert!(!modal.has_explicit_bounds());

        let floating = ModalConfig::floating();
        assert!(!floating.trap_focus);
        assert!(!floating.close_on_escape);
        assert!(!floating.backdrop);
        assert!(floating.clear_background);
    }

    #[test]
    fn modal_config_resolve_rect_sizing_and_explicit_area() {
        let viewport = Rect::new(0, 0, 80, 24);

        // Unconstrained defaults to full viewport
        assert_eq!(ModalConfig::new().resolve_rect(viewport), viewport);

        // Centered sized modal
        let centered = ModalConfig::new()
            .width(Constraint::Length(20))
            .height(Constraint::Length(6))
            .alignment(Alignment::CENTER);
        assert_eq!(centered.resolve_rect(viewport), Rect::new(30, 9, 20, 6));

        // Clamped explicit area
        let explicit = ModalConfig::new().area(Rect::new(70, 20, 20, 10));
        assert_eq!(explicit.resolve_rect(viewport), Rect::new(70, 20, 10, 4));
    }
}
