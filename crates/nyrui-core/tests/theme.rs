//! Unit and integration tests for `nyrui_core::theme` (**RFC-0001 §11.1**).
//!
//! Verifies:
//! - Built-in `Theme::dark()` and `Theme::light()` presets and all 13 `SemanticPalette` tokens.
//! - `BorderSet` presets and `ComponentStyles` derivation & customization.
//! - Root `Signal<Theme>` context provisioning during `create`, `on_mount`, and `render`.
//! - Live theme switching via `theme_signal.set(cx, new_theme)` invalidating subscribed
//!   components while skipping unsubscribed components, verified end-to-end with `TestBackend`.
//! - Batch coalescing, `set_if_changed` equality bailout, and subtree theme shadowing.

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Column, Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
use nyrui_core::props::Props;
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::RatatuiRenderer;
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::{
    ASCII_BORDER, BorderSet, Color, ColorCapability, ColorParseError, ComponentStyles, Modifier,
    SemanticPalette, Theme, ThemeLoadError, format_color, indexed_to_ansi16, parse_color,
    rgb_to_ansi16, rgb_to_ansi256,
};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::symbols::border;
use ratatui::widgets::BorderType;
use std::cell::Cell;
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Unit tests: SemanticPalette, BorderSet, ComponentStyles, Theme presets
// ---------------------------------------------------------------------------

#[test]
fn dark_and_light_presets_define_distinct_semantic_tokens() {
    let dark = SemanticPalette::dark();
    let light = SemanticPalette::light();

    // Default theme & palette use dark preset
    assert_eq!(SemanticPalette::default(), dark);
    assert_eq!(Theme::default(), Theme::dark());
    assert_ne!(dark, light);
    assert_ne!(Theme::dark(), Theme::light());

    // Verify exact official Nyverune brand TrueColor RGB tokens on the dark preset
    assert_eq!(dark.bg_primary, Color::Rgb(16, 13, 22));
    assert_eq!(dark.bg_surface, Color::Rgb(24, 18, 36));
    assert_eq!(dark.bg_elevated, Color::Rgb(33, 24, 43));
    assert_eq!(dark.fg_primary, Color::Rgb(246, 240, 252));
    assert_eq!(dark.fg_muted, Color::Rgb(139, 130, 151));
    assert_eq!(dark.accent, Color::Rgb(192, 132, 252));
    assert_eq!(dark.selection, Color::Rgb(76, 50, 104));
    assert_eq!(dark.border, Color::Rgb(46, 34, 66));
    assert_eq!(dark.border_focused, Color::Rgb(168, 85, 247));
    assert_eq!(dark.success, Color::Rgb(117, 214, 163));
    assert_eq!(dark.warning, Color::Rgb(255, 195, 107));
    assert_eq!(dark.danger, Color::Rgb(255, 92, 114));
    assert_eq!(dark.info, Color::Rgb(114, 183, 255));

    // Verify all 13 semantic tokens differ between dark and light presets
    assert_ne!(dark.bg_primary, light.bg_primary);
    assert_ne!(dark.bg_surface, light.bg_surface);
    assert_ne!(dark.bg_elevated, light.bg_elevated);
    assert_ne!(dark.fg_primary, light.fg_primary);
    assert_ne!(dark.fg_muted, light.fg_muted);
    assert_ne!(dark.accent, light.accent);
    assert_ne!(dark.selection, light.selection);
    assert_ne!(dark.border, light.border);
    assert_ne!(dark.border_focused, light.border_focused);
    assert_ne!(dark.success, light.success);
    assert_ne!(dark.warning, light.warning);
    assert_ne!(dark.danger, light.danger);
    assert_ne!(dark.info, light.info);

    // Verify internal visual hierarchy within each preset
    for palette in [dark, light] {
        assert_ne!(palette.bg_primary, palette.bg_surface);
        assert_ne!(palette.bg_surface, palette.bg_elevated);
        assert_ne!(palette.fg_primary, palette.fg_muted);
        assert_ne!(palette.border, palette.border_focused);
        assert_ne!(palette.success, palette.warning);
        assert_ne!(palette.warning, palette.danger);
        assert_ne!(palette.danger, palette.info);
        assert_ne!(palette.info, palette.success);
    }
}

#[test]
fn component_styles_derive_from_palette_and_support_customization() {
    let dark = Theme::dark();
    let light = Theme::light();

    assert_eq!(
        dark.components,
        ComponentStyles::from_palette(&dark.palette)
    );
    assert_eq!(
        light.components,
        ComponentStyles::from_palette(&light.palette)
    );
    assert_ne!(dark.components, light.components);

    // Check style derivation & modifiers
    assert_eq!(dark.text().fg, Some(dark.palette.fg_primary));
    assert_eq!(dark.heading().fg, Some(dark.palette.fg_primary));
    assert!(dark.heading().add_modifier.contains(Modifier::BOLD));
    assert_eq!(dark.muted().fg, Some(dark.palette.fg_muted));
    assert_eq!(dark.surface().bg, Some(dark.palette.bg_surface));
    assert_eq!(dark.elevated().bg, Some(dark.palette.bg_elevated));
    assert_eq!(dark.selection().bg, Some(dark.palette.selection));
    assert_eq!(dark.border().fg, Some(dark.palette.border));
    assert_eq!(dark.border_focused().fg, Some(dark.palette.border_focused));
    assert!(dark.border_focused().add_modifier.contains(Modifier::BOLD));
    assert_eq!(dark.accent().fg, Some(dark.palette.accent));
    assert_eq!(dark.success().fg, Some(dark.palette.success));
    assert_eq!(dark.warning().fg, Some(dark.palette.warning));
    assert_eq!(dark.danger().fg, Some(dark.palette.danger));
    assert_eq!(dark.info().fg, Some(dark.palette.info));

    // Check widget style presets
    assert_eq!(dark.components.button_primary.bg, Some(dark.palette.accent));
    assert_eq!(dark.components.button_danger.bg, Some(dark.palette.danger));
    assert!(
        dark.components
            .input_placeholder
            .add_modifier
            .contains(Modifier::ITALIC)
    );
    assert_eq!(dark.components.badge_success.bg, Some(dark.palette.success));
    assert_eq!(dark.components.badge_warning.bg, Some(dark.palette.warning));
    assert_eq!(dark.components.badge_danger.bg, Some(dark.palette.danger));
    assert_eq!(dark.components.badge_info.bg, Some(dark.palette.info));
    assert_eq!(
        dark.components.table_row_selected.bg,
        Some(dark.palette.selection)
    );
    assert_eq!(dark.components.modal.bg, Some(dark.palette.bg_elevated));

    // Custom palette & border overrides
    let mut custom_palette = SemanticPalette::dark();
    custom_palette.accent = Color::Rgb(255, 128, 0);
    let custom_theme = Theme::from_palette(custom_palette).with_borders(BorderSet::ascii());

    assert_eq!(custom_theme.palette.accent, Color::Rgb(255, 128, 0));
    assert_eq!(
        custom_theme.components.button_primary.bg,
        Some(Color::Rgb(255, 128, 0))
    );
    assert_eq!(custom_theme.borders.normal, ASCII_BORDER);
    assert_eq!(custom_theme.borders.focused, ASCII_BORDER);
    assert_eq!(custom_theme.borders.modal, ASCII_BORDER);
}

#[test]
fn border_set_presets_and_conversions() {
    let rounded = BorderSet::rounded();
    assert_eq!(BorderSet::default(), rounded);
    assert_eq!(rounded.normal, border::ROUNDED);

    let plain = BorderSet::plain();
    assert_eq!(plain.normal, border::PLAIN);
    assert_eq!(plain.focused, border::THICK);
    assert_eq!(plain.modal, border::DOUBLE);

    let custom = BorderSet::rounded()
        .with_normal(border::PLAIN)
        .with_focused(border::THICK)
        .with_modal(border::DOUBLE);
    assert_eq!(custom, plain);

    let from_type = BorderSet::from(BorderType::Double);
    assert_eq!(from_type, BorderSet::double());

    let from_set = BorderSet::from(border::THICK);
    assert_eq!(from_set, BorderSet::thick());
}

// ---------------------------------------------------------------------------
// Integration tests: Root Signal<Theme> context & live theme switching
// ---------------------------------------------------------------------------

#[test]
fn root_context_provides_theme_signal_during_create_mount_and_render() {
    let saw_in_create = Rc::new(Cell::new(false));
    let saw_in_mount = Rc::new(Cell::new(false));
    let saw_in_render = Rc::new(Cell::new(false));

    #[derive(Clone)]
    struct ProbeProps {
        saw_in_create: Rc<Cell<bool>>,
        saw_in_mount: Rc<Cell<bool>>,
        saw_in_render: Rc<Cell<bool>>,
    }
    impl Props for ProbeProps {}

    struct ProbeRoot;
    impl Component for ProbeRoot {
        type Props = ProbeProps;
        type Message = ();

        fn create(props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
            if let Some(sig) = ctx.use_context::<Signal<Theme>>() {
                props.saw_in_create.set(sig.get(ctx) == Theme::light());
            }
            Self
        }

        fn on_mount(&mut self, ctx: &mut ComponentContext<Self>) {
            // Verify theme_signal helper matches use_context::<Signal<Theme>>()
            assert_eq!(ctx.theme_signal(), ctx.use_context::<Signal<Theme>>());
            assert_eq!(ctx.theme(), Theme::light());
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            props.saw_in_mount.set(ctx.theme_signal().is_some());
            UiNode::component_of::<ProbeLeaf>(props.clone()).with_key("leaf")
        }
    }

    struct ProbeLeaf;
    impl Component for ProbeLeaf {
        type Props = ProbeProps;
        type Message = ();

        fn create(_props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
            assert!(ctx.use_context::<Signal<Theme>>().is_some());
            assert_eq!(ctx.theme(), Theme::light());
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            let is_light = ctx.with_theme(|t| *t == Theme::light());
            props.saw_in_render.set(is_light);
            UiNode::text("ok")
        }
    }

    let mut runtime = Runtime::new().with_theme(Theme::light());
    let desc = ComponentDescriptor::of::<ProbeRoot>(
        ProbeProps {
            saw_in_create: saw_in_create.clone(),
            saw_in_mount: saw_in_mount.clone(),
            saw_in_render: saw_in_render.clone(),
        },
        NodeKey::Explicit(Key::from("root")),
    );
    let root_id = runtime.mount_root(desc);

    assert!(saw_in_create.get());
    assert!(saw_in_mount.get());
    assert!(saw_in_render.get());
    assert_eq!(
        runtime.arena.use_context::<Signal<Theme>>(root_id),
        Some(runtime.theme_signal())
    );
}

#[test]
fn live_theme_switch_invalidates_subscribed_components_and_updates_rendered_output() {
    #[derive(Clone)]
    struct CounterProps {
        renders: Rc<Cell<usize>>,
    }
    impl Props for CounterProps {
        fn props_eq(&self, _other: &Self) -> bool {
            true
        }
    }

    #[derive(Clone)]
    struct RootProps {
        root_renders: Rc<Cell<usize>>,
        heading_renders: Rc<Cell<usize>>,
        caption_renders: Rc<Cell<usize>>,
        static_renders: Rc<Cell<usize>>,
    }
    impl Props for RootProps {
        fn props_eq(&self, _other: &Self) -> bool {
            true
        }
    }

    struct RootView;
    impl Component for RootView {
        type Props = RootProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            props.root_renders.set(props.root_renders.get() + 1);
            Column::new()
                .child(
                    UiNode::component_of::<ThemedHeading>(CounterProps {
                        renders: props.heading_renders.clone(),
                    })
                    .with_key("heading")
                    .with_constraint(Constraint::Length(1)),
                )
                .child(
                    UiNode::component_of::<ThemedCaption>(CounterProps {
                        renders: props.caption_renders.clone(),
                    })
                    .with_key("caption")
                    .with_constraint(Constraint::Length(1)),
                )
                .child(
                    UiNode::component_of::<StaticLabel>(CounterProps {
                        renders: props.static_renders.clone(),
                    })
                    .with_key("static")
                    .with_constraint(Constraint::Length(1)),
                )
                .into_node()
        }
    }

    /// Reads `Signal<Theme>` explicitly via `ctx.use_context::<Signal<Theme>>()`.
    struct ThemedHeading;
    impl Component for ThemedHeading {
        type Props = CounterProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            props.renders.set(props.renders.get() + 1);
            let theme_signal = ctx
                .use_context::<Signal<Theme>>()
                .expect("root Signal<Theme> must be provided");
            let theme = theme_signal.get(ctx);
            TextNode::new("Heading").style(theme.heading()).into_node()
        }
    }

    /// Reads `Theme` via `ctx.with_theme(...)` convenience helper.
    struct ThemedCaption;
    impl Component for ThemedCaption {
        type Props = CounterProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            props.renders.set(props.renders.get() + 1);
            let style = ctx.with_theme(Theme::muted);
            TextNode::new("Caption").style(style).into_node()
        }
    }

    /// Never reads the theme signal and must remain clean on theme switches.
    struct StaticLabel;
    impl Component for StaticLabel {
        type Props = CounterProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            props.renders.set(props.renders.get() + 1);
            TextNode::new("Static").into_node()
        }
    }

    let root_renders = Rc::new(Cell::new(0));
    let heading_renders = Rc::new(Cell::new(0));
    let caption_renders = Rc::new(Cell::new(0));
    let static_renders = Rc::new(Cell::new(0));

    let mut runtime = Runtime::new();
    let root_id = runtime.mount_root(ComponentDescriptor::of::<RootView>(
        RootProps {
            root_renders: root_renders.clone(),
            heading_renders: heading_renders.clone(),
            caption_renders: caption_renders.clone(),
            static_renders: static_renders.clone(),
        },
        NodeKey::Explicit(Key::from("root")),
    ));

    // Locate mounted child NodeIds: root -> Column -> [heading, caption, static]
    let col_id = runtime.arena.get(root_id).expect("root exists").children[0];
    let col_children = runtime
        .arena
        .get(col_id)
        .expect("column exists")
        .children
        .clone();
    assert_eq!(col_children.len(), 3);
    let heading_id = col_children[0];
    let caption_id = col_children[1];
    let static_id = col_children[2];

    // Initial mount rendered every component once
    assert_eq!(root_renders.get(), 1);
    assert_eq!(heading_renders.get(), 1);
    assert_eq!(caption_renders.get(), 1);
    assert_eq!(static_renders.get(), 1);

    // Draw initial frame (dark theme) onto a headless TestBackend
    let viewport = Rect::new(0, 0, 20, 3);
    let backend = TestBackend::new(viewport.width, viewport.height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    runtime.layout(root_id, viewport);
    terminal
        .draw(|frame| {
            RatatuiRenderer::new().draw(frame, &runtime.arena, root_id);
        })
        .expect("initial draw");

    let dark = Theme::dark();
    let buf_dark = terminal.backend().buffer();
    assert_eq!(buf_dark[(0, 0)].symbol(), "H");
    assert_eq!(buf_dark[(0, 0)].fg, dark.palette.fg_primary);
    assert!(buf_dark[(0, 0)].modifier.contains(Modifier::BOLD));
    assert_eq!(buf_dark[(0, 1)].symbol(), "C");
    assert_eq!(buf_dark[(0, 1)].fg, dark.palette.fg_muted);

    // Perform live theme switch via theme_signal.set(cx, new_theme)
    let theme_signal = runtime.theme_signal();
    theme_signal.set(&runtime, Theme::light());

    // Subscribed components are marked dirty; unsubscribed components are NOT
    assert!(runtime.is_dirty());
    assert!(runtime.reactive_graph.is_node_dirty(heading_id));
    assert!(runtime.reactive_graph.is_node_dirty(caption_id));
    assert!(!runtime.reactive_graph.is_node_dirty(static_id));
    assert!(!runtime.reactive_graph.is_node_dirty(root_id));

    // Flush dirty queue: only subscribed components (and their updated TextComponent children) re-render
    let rendered = runtime.flush();
    assert!(rendered >= 2);
    assert_eq!(root_renders.get(), 1);
    assert_eq!(heading_renders.get(), 2);
    assert_eq!(caption_renders.get(), 2);
    assert_eq!(static_renders.get(), 1);

    // Re-layout and draw updated frame: verify cells reflect light theme tokens
    runtime.layout(root_id, viewport);
    terminal
        .draw(|frame| {
            RatatuiRenderer::new().draw(frame, &runtime.arena, root_id);
        })
        .expect("light theme draw");

    let light = Theme::light();
    let buf_light = terminal.backend().buffer();
    assert_eq!(buf_light[(0, 0)].symbol(), "H");
    assert_eq!(buf_light[(0, 0)].fg, light.palette.fg_primary);
    assert!(buf_light[(0, 0)].modifier.contains(Modifier::BOLD));
    assert_eq!(buf_light[(0, 1)].symbol(), "C");
    assert_eq!(buf_light[(0, 1)].fg, light.palette.fg_muted);
}

#[test]
fn theme_switch_inside_component_update_and_batch_coalescing() {
    #[derive(Clone)]
    struct AppProps {
        child_renders: Rc<Cell<usize>>,
        last_fg: Rc<Cell<Color>>,
    }
    impl Props for AppProps {
        fn props_eq(&self, _other: &Self) -> bool {
            true
        }
    }

    enum AppMsg {
        SwitchToLight,
        SwitchToDark,
    }

    struct ThemeControllerApp;
    impl Component for ThemeControllerApp {
        type Props = AppProps;
        type Message = AppMsg;

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn update(&mut self, msg: Self::Message, ctx: &mut ComponentContext<Self>) -> ShouldRender {
            let theme_signal = ctx
                .use_context::<Signal<Theme>>()
                .expect("root theme signal must exist");
            match msg {
                AppMsg::SwitchToLight => theme_signal.set(ctx, Theme::light()),
                AppMsg::SwitchToDark => theme_signal.set(ctx, Theme::dark()),
            }
            // Controller itself does not need to re-render; only subscribed children should.
            ShouldRender::No
        }

        fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            UiNode::component_of::<ThemedChild>(props.clone()).with_key("child")
        }
    }

    struct ThemedChild;
    impl Component for ThemedChild {
        type Props = AppProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            props.child_renders.set(props.child_renders.get() + 1);
            let theme = ctx.theme();
            props.last_fg.set(theme.palette.fg_primary);
            TextNode::new("Styled").style(theme.text()).into_node()
        }
    }

    let child_renders = Rc::new(Cell::new(0));
    let last_fg = Rc::new(Cell::new(Color::Reset));

    let mut runtime = Runtime::new();
    let root_id = runtime.mount_root(ComponentDescriptor::of::<ThemeControllerApp>(
        AppProps {
            child_renders: child_renders.clone(),
            last_fg: last_fg.clone(),
        },
        NodeKey::Explicit(Key::from("app")),
    ));

    assert_eq!(child_renders.get(), 1);
    assert_eq!(last_fg.get(), Theme::dark().palette.fg_primary);

    // Send a message that calls `theme_signal.set(ctx, Theme::light())` from Component::update
    runtime.send_message(root_id, AppMsg::SwitchToLight);
    runtime.flush();

    assert_eq!(child_renders.get(), 2);
    assert_eq!(last_fg.get(), Theme::light().palette.fg_primary);

    // Batch multiple theme mutations: subscribed child re-renders only once with the final theme
    let theme_signal = runtime.theme_signal();
    runtime.batch(|cx| {
        theme_signal.set(cx, Theme::dark());
        theme_signal.set(cx, Theme::light());
        theme_signal.set(cx, Theme::dark());
    });

    assert_eq!(child_renders.get(), 3);
    assert_eq!(last_fg.get(), Theme::dark().palette.fg_primary);

    // Identical theme write via `set_theme_if_changed` does not invalidate subscribers
    assert!(!runtime.set_theme_if_changed(Theme::dark()));
    assert!(!runtime.is_dirty());
    assert_eq!(runtime.flush(), 0);
    assert_eq!(child_renders.get(), 3);

    // Distinct theme write via `set_theme_if_changed` invalidates subscribers
    assert!(runtime.set_theme_if_changed(Theme::light()));
    assert!(runtime.flush() >= 1);
    assert_eq!(child_renders.get(), 4);
    assert_eq!(last_fg.get(), Theme::light().palette.fg_primary);

    // Switching back via message works identically
    runtime.send_message(root_id, AppMsg::SwitchToDark);
    runtime.flush();
    assert_eq!(child_renders.get(), 5);
    assert_eq!(last_fg.get(), Theme::dark().palette.fg_primary);
}

#[test]
fn subtree_theme_signal_shadowing_isolates_invalidations() {
    #[derive(Clone)]
    struct LeafProps {
        renders: Rc<Cell<usize>>,
        last_accent: Rc<Cell<Color>>,
    }
    impl Props for LeafProps {
        fn props_eq(&self, _other: &Self) -> bool {
            true
        }
    }

    #[derive(Clone)]
    struct OverrideProps {
        local_signal: Signal<Theme>,
        leaf: LeafProps,
    }
    impl Props for OverrideProps {
        fn props_eq(&self, _other: &Self) -> bool {
            true
        }
    }

    #[derive(Clone)]
    struct SplitRootProps {
        local_signal: Signal<Theme>,
        global_leaf: LeafProps,
        scoped_leaf: LeafProps,
    }
    impl Props for SplitRootProps {
        fn props_eq(&self, _other: &Self) -> bool {
            true
        }
    }

    struct SplitRoot;
    impl Component for SplitRoot {
        type Props = SplitRootProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            Column::new()
                .child(
                    UiNode::component_of::<AccentLeaf>(props.global_leaf.clone())
                        .with_key("global_leaf"),
                )
                .child(
                    UiNode::component_of::<ThemeScope>(OverrideProps {
                        local_signal: props.local_signal,
                        leaf: props.scoped_leaf.clone(),
                    })
                    .with_key("scoped_branch"),
                )
                .into_node()
        }
    }

    struct ThemeScope;
    impl Component for ThemeScope {
        type Props = OverrideProps;
        type Message = ();

        fn create(props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
            // Shadow the root Signal<Theme> for this subtree
            ctx.provide_context(props.local_signal);
            Self
        }

        fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
            UiNode::component_of::<AccentLeaf>(props.leaf.clone()).with_key("scoped_leaf")
        }
    }

    struct AccentLeaf;
    impl Component for AccentLeaf {
        type Props = LeafProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            props.renders.set(props.renders.get() + 1);
            let accent = ctx.with_theme(|t| t.palette.accent);
            props.last_accent.set(accent);
            UiNode::text("leaf")
        }
    }

    let mut runtime = Runtime::new();
    let local_signal = runtime.reactive_graph.create_signal(Theme::light());

    let global_renders = Rc::new(Cell::new(0));
    let global_accent = Rc::new(Cell::new(Color::Reset));
    let scoped_renders = Rc::new(Cell::new(0));
    let scoped_accent = Rc::new(Cell::new(Color::Reset));

    runtime.mount_root(ComponentDescriptor::of::<SplitRoot>(
        SplitRootProps {
            local_signal,
            global_leaf: LeafProps {
                renders: global_renders.clone(),
                last_accent: global_accent.clone(),
            },
            scoped_leaf: LeafProps {
                renders: scoped_renders.clone(),
                last_accent: scoped_accent.clone(),
            },
        },
        NodeKey::Explicit(Key::from("root")),
    ));

    // Global leaf saw dark (root); scoped leaf saw light (shadowed)
    assert_eq!(global_accent.get(), Theme::dark().palette.accent);
    assert_eq!(scoped_accent.get(), Theme::light().palette.accent);
    assert_eq!(global_renders.get(), 1);
    assert_eq!(scoped_renders.get(), 1);

    // Updating root theme invalidates ONLY the global leaf
    let mut custom_global = Theme::dark();
    custom_global.palette.accent = Color::Rgb(10, 200, 120);
    runtime.theme_signal().set(&runtime, custom_global);
    assert!(runtime.flush() >= 1);
    assert_eq!(global_renders.get(), 2);
    assert_eq!(scoped_renders.get(), 1);
    assert_eq!(global_accent.get(), Color::Rgb(10, 200, 120));
    assert_eq!(scoped_accent.get(), Theme::light().palette.accent);

    // Updating local shadowed theme invalidates ONLY the scoped leaf
    let mut custom_local = Theme::light();
    custom_local.palette.accent = Color::Rgb(220, 40, 180);
    local_signal.set(&runtime, custom_local);
    assert!(runtime.flush() >= 1);
    assert_eq!(global_renders.get(), 2);
    assert_eq!(scoped_renders.get(), 2);
    assert_eq!(global_accent.get(), Color::Rgb(10, 200, 120));
    assert_eq!(scoped_accent.get(), Color::Rgb(220, 40, 180));
}

// ---------------------------------------------------------------------------
// Color capability detection & ANSI 256 / ANSI 16 graceful degradation
// ---------------------------------------------------------------------------

#[test]
fn color_capability_detection_from_env() {
    assert_eq!(
        ColorCapability::detect_from_env(Some("truecolor"), Some("xterm-256color"), None),
        ColorCapability::TrueColor
    );
    assert_eq!(
        ColorCapability::detect_from_env(Some("24bit"), None, None),
        ColorCapability::TrueColor
    );
    assert_eq!(
        ColorCapability::detect_from_env(None, Some("xterm-direct"), None),
        ColorCapability::TrueColor
    );
    assert_eq!(
        ColorCapability::detect_from_env(None, Some("xterm"), Some("WezTerm")),
        ColorCapability::TrueColor
    );
    assert_eq!(
        ColorCapability::detect_from_env(None, Some("xterm-256color"), None),
        ColorCapability::Ansi256
    );
    assert_eq!(
        ColorCapability::detect_from_env(None, Some("tmux-256color"), None),
        ColorCapability::Ansi256
    );
    assert_eq!(
        ColorCapability::detect_from_env(None, Some("vt100"), None),
        ColorCapability::Ansi16
    );
    assert_eq!(
        ColorCapability::detect_from_env(None, None, None),
        ColorCapability::Ansi16
    );
}

#[test]
fn nyverune_brand_tokens_degrade_to_exact_ansi256_and_ansi16_codes() {
    // Official calibrated ANSI 256 codes from Nyverune brand guidelines
    let dark_256 = SemanticPalette::dark_ansi256();
    assert_eq!(dark_256.bg_primary, Color::Indexed(233));
    assert_eq!(dark_256.bg_surface, Color::Indexed(234));
    assert_eq!(dark_256.bg_elevated, Color::Indexed(235));
    assert_eq!(dark_256.fg_primary, Color::Indexed(255));
    assert_eq!(dark_256.fg_muted, Color::Indexed(245));
    assert_eq!(dark_256.accent, Color::Indexed(183));
    assert_eq!(dark_256.selection, Color::Indexed(60));
    assert_eq!(dark_256.border, Color::Indexed(238));
    assert_eq!(dark_256.border_focused, Color::Indexed(135));
    assert_eq!(dark_256.success, Color::Indexed(114));
    assert_eq!(dark_256.warning, Color::Indexed(215));
    assert_eq!(dark_256.danger, Color::Indexed(203));
    assert_eq!(dark_256.info, Color::Indexed(75));

    // Official calibrated ANSI 16 colors from Nyverune brand guidelines
    let dark_16 = SemanticPalette::dark_ansi16();
    assert_eq!(dark_16.bg_primary, Color::Black);
    assert_eq!(dark_16.bg_surface, Color::Black);
    assert_eq!(dark_16.bg_elevated, Color::DarkGray);
    assert_eq!(dark_16.fg_primary, Color::White);
    assert_eq!(dark_16.fg_muted, Color::DarkGray);
    assert_eq!(dark_16.accent, Color::LightCyan);
    assert_eq!(dark_16.selection, Color::DarkGray);
    assert_eq!(dark_16.border, Color::DarkGray);
    assert_eq!(dark_16.border_focused, Color::Magenta);
    assert_eq!(dark_16.success, Color::Green);
    assert_eq!(dark_16.warning, Color::Yellow);
    assert_eq!(dark_16.danger, Color::Red);
    assert_eq!(dark_16.info, Color::Blue);

    // Brand secondary token (#FF5CB8) also maps to exact ANSI 256 / 16 codes
    assert_eq!(rgb_to_ansi256(255, 92, 184), 205);
    assert_eq!(rgb_to_ansi16(255, 92, 184), Color::LightMagenta);
}

#[test]
fn arbitrary_rgb_and_theme_degradation_preserves_modifiers_and_updates_runtime() {
    // Arbitrary RGB colors degrade cleanly to ANSI 256 and ANSI 16
    assert_eq!(rgb_to_ansi256(255, 0, 0), 196);
    assert_eq!(rgb_to_ansi16(255, 0, 0), Color::Red);
    assert_eq!(indexed_to_ansi16(5), Color::Magenta);
    assert_eq!(indexed_to_ansi16(15), Color::White);
    assert_eq!(indexed_to_ansi16(232), Color::Black);
    assert_eq!(indexed_to_ansi16(255), Color::White);

    // Theme::dark_for / light_for degrade both palette and component styles while preserving modifiers
    let theme_256 = Theme::dark_for(ColorCapability::Ansi256);
    assert_eq!(theme_256.palette.border_focused, Color::Indexed(135));
    assert_eq!(
        theme_256.components.border_focused.fg,
        Some(Color::Indexed(135))
    );
    assert!(
        theme_256
            .components
            .border_focused
            .add_modifier
            .contains(Modifier::BOLD)
    );

    let theme_16 = Theme::light_for(ColorCapability::Ansi16);
    assert!(!matches!(
        theme_16.palette.bg_primary,
        Color::Rgb(_, _, _) | Color::Indexed(_)
    ));
    assert!(!matches!(
        theme_16.palette.fg_primary,
        Color::Rgb(_, _, _) | Color::Indexed(_)
    ));
    assert!(!matches!(
        theme_16.palette.accent,
        Color::Rgb(_, _, _) | Color::Indexed(_)
    ));
    assert!(
        theme_16
            .components
            .heading
            .add_modifier
            .contains(Modifier::BOLD)
    );

    // Runtime::with_color_capability adapts the root Signal<Theme> for non-RGB terminals
    let runtime = Runtime::new().with_color_capability(ColorCapability::Ansi16);
    assert_eq!(runtime.theme(), Theme::dark_for(ColorCapability::Ansi16));
}

// ---------------------------------------------------------------------------
// Color string parsing & TOML theme deserialization / serialization
// ---------------------------------------------------------------------------

#[test]
fn parse_color_supports_hex_named_ansi_rgb_and_indexed_formats() {
    // 6-digit hex (#RRGGBB), case-insensitive & trimmed
    assert_eq!(parse_color("#A855F7"), Ok(Color::Rgb(168, 85, 247)));
    assert_eq!(parse_color("  #100d16  "), Ok(Color::Rgb(16, 13, 22)));
    assert_eq!(parse_color("#000000"), Ok(Color::Rgb(0, 0, 0)));
    assert_eq!(parse_color("#FFFFFF"), Ok(Color::Rgb(255, 255, 255)));

    // 3-digit shorthand hex (#RGB)
    assert_eq!(parse_color("#f0a"), Ok(Color::Rgb(255, 0, 170)));
    assert_eq!(parse_color("#123"), Ok(Color::Rgb(0x11, 0x22, 0x33)));

    // Functional rgb(r, g, b)
    assert_eq!(
        parse_color("rgb(168, 85, 247)"),
        Ok(Color::Rgb(168, 85, 247))
    );
    assert_eq!(parse_color("RGB(0,128,255)"), Ok(Color::Rgb(0, 128, 255)));

    // Named ANSI 16 colors (snake_case, kebab-case, bright aliases, case-insensitive)
    assert_eq!(parse_color("reset"), Ok(Color::Reset));
    assert_eq!(parse_color("default"), Ok(Color::Reset));
    assert_eq!(parse_color("black"), Ok(Color::Black));
    assert_eq!(parse_color("red"), Ok(Color::Red));
    assert_eq!(parse_color("green"), Ok(Color::Green));
    assert_eq!(parse_color("yellow"), Ok(Color::Yellow));
    assert_eq!(parse_color("blue"), Ok(Color::Blue));
    assert_eq!(parse_color("magenta"), Ok(Color::Magenta));
    assert_eq!(parse_color("purple"), Ok(Color::Magenta));
    assert_eq!(parse_color("cyan"), Ok(Color::Cyan));
    assert_eq!(parse_color("gray"), Ok(Color::Gray));
    assert_eq!(parse_color("grey"), Ok(Color::Gray));
    assert_eq!(parse_color("dark_gray"), Ok(Color::DarkGray));
    assert_eq!(parse_color("dark-grey"), Ok(Color::DarkGray));
    assert_eq!(parse_color("bright_black"), Ok(Color::DarkGray));
    assert_eq!(parse_color("light_red"), Ok(Color::LightRed));
    assert_eq!(parse_color("bright-red"), Ok(Color::LightRed));
    assert_eq!(parse_color("light_green"), Ok(Color::LightGreen));
    assert_eq!(parse_color("light_yellow"), Ok(Color::LightYellow));
    assert_eq!(parse_color("light_blue"), Ok(Color::LightBlue));
    assert_eq!(parse_color("light_magenta"), Ok(Color::LightMagenta));
    assert_eq!(parse_color("bright_cyan"), Ok(Color::LightCyan));
    assert_eq!(parse_color("white"), Ok(Color::White));
    assert_eq!(parse_color("BRIGHT_WHITE"), Ok(Color::White));

    // Indexed 256-color forms
    assert_eq!(parse_color("indexed(135)"), Ok(Color::Indexed(135)));
    assert_eq!(parse_color("ansi256(233)"), Ok(Color::Indexed(233)));
    assert_eq!(parse_color("color256(75)"), Ok(Color::Indexed(75)));
    assert_eq!(parse_color("205"), Ok(Color::Indexed(205)));

    // Round-trip format_color -> parse_color across all variants
    let samples = [
        Color::Reset,
        Color::Black,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::Gray,
        Color::DarkGray,
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
        Color::White,
        Color::Indexed(183),
        Color::Rgb(168, 85, 247),
    ];
    for color in samples {
        assert_eq!(parse_color(&format_color(color)), Ok(color));
    }

    // Reject invalid inputs cleanly
    assert_eq!(parse_color(""), Err(ColorParseError::Empty));
    assert_eq!(parse_color("   "), Err(ColorParseError::Empty));
    assert!(matches!(
        parse_color("#12345"),
        Err(ColorParseError::InvalidHex(_))
    ));
    assert!(matches!(
        parse_color("#GGGGGG"),
        Err(ColorParseError::InvalidHex(_))
    ));
    assert!(matches!(
        parse_color("#+12345"),
        Err(ColorParseError::InvalidHex(_))
    ));
    assert!(matches!(
        parse_color("rgb(256, 0, 0)"),
        Err(ColorParseError::InvalidRgb(_))
    ));
    assert!(matches!(
        parse_color("rgb(1, 2)"),
        Err(ColorParseError::InvalidRgb(_))
    ));
    assert!(matches!(
        parse_color("indexed(999)"),
        Err(ColorParseError::InvalidIndexed(_))
    ));
    assert!(matches!(
        parse_color("300"),
        Err(ColorParseError::InvalidIndexed(_))
    ));
    assert!(matches!(
        parse_color("ultraviolet"),
        Err(ColorParseError::UnknownColor(_))
    ));
}

#[test]
fn theme_from_toml_parses_hex_ansi_borders_and_component_overrides() {
    let toml_src = r##"
variant = "dark"

[palette]
bg_primary = "#0B0A10"
fg_primary = "white"
accent = "#FF5CB8"
border_focused = "light_magenta"
danger = "red"
info = 75
warning = [255, 200, 80]

[borders]
normal = "plain"
focused = "thick"
modal = "double"

[components.heading]
fg = "#C084FC"
modifiers = ["bold", "underlined"]

[components.button_primary]
fg = "black"
bg = "cyan"
modifiers = ["bold"]
"##;

    let theme = Theme::from_toml(toml_src).expect("valid theme TOML");

    // Overridden tokens
    assert_eq!(theme.palette.bg_primary, Color::Rgb(11, 10, 16));
    assert_eq!(theme.palette.fg_primary, Color::White);
    assert_eq!(theme.palette.accent, Color::Rgb(255, 92, 184));
    assert_eq!(theme.palette.border_focused, Color::LightMagenta);
    assert_eq!(theme.palette.danger, Color::Red);
    assert_eq!(theme.palette.info, Color::Indexed(75));
    assert_eq!(theme.palette.warning, Color::Rgb(255, 200, 80));

    // Unspecified tokens inherited from dark preset
    assert_eq!(theme.palette.bg_surface, SemanticPalette::dark().bg_surface);
    assert_eq!(theme.palette.success, SemanticPalette::dark().success);

    // Borders
    assert_eq!(theme.borders, BorderSet::plain());

    // Component overrides + derived defaults
    assert_eq!(theme.components.heading.fg, Some(Color::Rgb(192, 132, 252)));
    assert_eq!(
        theme.components.heading.add_modifier,
        Modifier::BOLD | Modifier::UNDERLINED
    );
    assert_eq!(theme.components.button_primary.fg, Some(Color::Black));
    assert_eq!(theme.components.button_primary.bg, Some(Color::Cyan));
    assert_eq!(theme.components.button_primary.add_modifier, Modifier::BOLD);
    // Un-overridden component styles derive from the merged palette
    assert_eq!(theme.components.button_danger.bg, Some(Color::Red));

    // Quantized load for limited terminals
    let quantized_256 =
        Theme::from_toml_for(toml_src, ColorCapability::Ansi256).expect("quantized 256");
    assert_eq!(quantized_256.palette.accent, Color::Indexed(205));
    assert_eq!(
        quantized_256.components.heading.fg,
        Some(Color::Indexed(183))
    );
    assert_eq!(
        quantized_256.components.heading.add_modifier,
        Modifier::BOLD | Modifier::UNDERLINED
    );

    let quantized_16 =
        Theme::from_toml_for(toml_src, ColorCapability::Ansi16).expect("quantized 16");
    assert_eq!(quantized_16.palette.accent, Color::LightMagenta);
    assert_eq!(quantized_16.components.heading.fg, Some(Color::LightCyan));
}

#[test]
fn theme_from_toml_loads_official_nyverune_brand_format_and_roundtrips() {
    // Matches the exact structure of ~/nyverune/brand/tokens/toml/nyverune.toml
    let brand_toml = r##"
[theme]
name = "Nyverune"
author = "Nyverune"
variant = "dark"

[colors]
background    = "#100D16"
foreground    = "#F6F0FC"
surface       = "#181224"
surface_muted = "#21182B"
primary       = "#A855F7"
secondary     = "#FF5CB8"
accent        = "#C084FC"
muted         = "#8B8297"
selection     = "#4C3268"
border        = "#2E2242"
error         = "#FF5C72"
warning       = "#FFC36B"
success       = "#75D6A3"
info          = "#72B7FF"
"##;

    let loaded = Theme::from_toml(brand_toml).expect("brand TOML loads");
    assert_eq!(loaded, Theme::dark());

    // Round-trip serialize -> deserialize preserves exact Theme equality for both presets
    for preset in [
        Theme::dark(),
        Theme::light(),
        Theme::dark_for(ColorCapability::Ansi256).with_borders(BorderSet::plain()),
        Theme::dark_for(ColorCapability::Ansi16).with_borders(BorderSet::ascii()),
    ] {
        let serialized = preset.to_toml().expect("serialize theme");
        let reparsed = Theme::from_toml(&serialized).expect("reparse serialized theme");
        assert_eq!(reparsed, preset);
    }
}

#[test]
fn theme_from_toml_file_and_error_diagnostics() {
    // File loading via temp file
    let tmp_path =
        std::env::temp_dir().join(format!("nyrui_theme_test_{}.toml", std::process::id()));
    let file_toml = r##"
variant = "light"
borders = "ascii"

[palette]
accent = "#123456"
"##;
    std::fs::write(&tmp_path, file_toml).expect("write temp theme file");
    let from_file = Theme::from_toml_file(&tmp_path).expect("load theme file");
    let from_file_16 =
        Theme::from_toml_file_for(&tmp_path, ColorCapability::Ansi16).expect("load quantized");
    let _ = std::fs::remove_file(&tmp_path);

    assert_eq!(
        from_file.palette.bg_primary,
        SemanticPalette::light().bg_primary
    );
    assert_eq!(from_file.palette.accent, Color::Rgb(0x12, 0x34, 0x56));
    assert_eq!(from_file.borders, BorderSet::ascii());
    assert!(!matches!(
        from_file_16.palette.accent,
        Color::Rgb(_, _, _) | Color::Indexed(_)
    ));

    // Error diagnostics
    assert!(matches!(
        Theme::from_toml("variant = \"sepia\""),
        Err(ThemeLoadError::InvalidVariant(_))
    ));
    assert!(matches!(
        Theme::from_toml("borders = \"neon\""),
        Err(ThemeLoadError::InvalidBorderStyle(_))
    ));
    assert!(matches!(
        Theme::from_toml("[palette]\naccent = \"#ZZZZZZ\""),
        Err(ThemeLoadError::InvalidColor { field, .. }) if field == "palette.accent"
    ));
    assert!(matches!(
        Theme::from_toml("[components.heading]\nmodifiers = [\"sparkle\"]"),
        Err(ThemeLoadError::InvalidModifier { field, value })
            if field == "components.heading.modifiers" && value == "sparkle"
    ));
    assert!(matches!(
        Theme::from_toml("not valid toml = = ="),
        Err(ThemeLoadError::Toml(_))
    ));
    assert!(matches!(
        Theme::from_toml_file("/nonexistent/nyrui_missing_theme_file.toml"),
        Err(ThemeLoadError::Io(_))
    ));
}

#[test]
fn rgb_quantization_covers_cube_corners_grayscale_and_ansi16_boundaries() {
    // Pure RGB cube corners in xterm 256
    assert_eq!(rgb_to_ansi256(0, 0, 0), 16);
    assert_eq!(rgb_to_ansi256(255, 255, 255), 231);
    assert_eq!(rgb_to_ansi256(255, 0, 0), 196);
    assert_eq!(rgb_to_ansi256(0, 255, 0), 46);
    assert_eq!(rgb_to_ansi256(0, 0, 255), 21);

    // Mid-gray prefers the 24-step grayscale ramp (232..=255) over the 6x6x6 cube
    assert_eq!(rgb_to_ansi256(128, 128, 128), 244);

    // Standard ANSI 16 primaries & brights
    assert_eq!(rgb_to_ansi16(0, 0, 0), Color::Black);
    assert_eq!(rgb_to_ansi16(255, 255, 255), Color::White);
    assert_eq!(rgb_to_ansi16(0, 187, 0), Color::Green);
    assert_eq!(rgb_to_ansi16(0, 0, 187), Color::Blue);
    assert_eq!(rgb_to_ansi16(255, 85, 85), Color::LightRed);
    assert_eq!(rgb_to_ansi16(85, 255, 255), Color::LightCyan);
    assert_eq!(rgb_to_ansi16(85, 85, 85), Color::DarkGray);
    assert_eq!(rgb_to_ansi16(187, 187, 187), Color::Gray);

    // Determinism across repeated invocations
    for r in [0u8, 64, 128, 192, 255] {
        for g in [0u8, 128, 255] {
            for b in [0u8, 128, 255] {
                assert_eq!(rgb_to_ansi256(r, g, b), rgb_to_ansi256(r, g, b));
                assert_eq!(rgb_to_ansi16(r, g, b), rgb_to_ansi16(r, g, b));
            }
        }
    }
}
