//! # Nyrui Core
//!
//! Core runtime primitives, generational arena storage, reconciliation algorithms,
//! fine-grained reactivity, 3-phase event dispatch, spatial layout, semantic theming,
//! modal overlays, typed routing, forms, and action contracts for the Nyrui declarative
//! TUI framework (**RFC-0001** & **RFC-0002**).
//!
//! ## Architecture Overview
//!
//! - [`runtime`]: Single-threaded generational [`Arena`], top-down dirty-node reconciler,
//!   batched [`Scheduler`], and Tokio async message bridge ([`UiSender`]).
//! - [`reactivity`]: Fine-grained [`Signal<T>`] and lazy diamond-safe [`Computed<T>`] with
//!   automatic read-time dependency tracking.
//! - [`component`] & [`node`]: Retained [`Component`] lifecycle traits and short-lived
//!   [`UiNode`] declarative descriptions.
//! - [`layout`] & [`renderer`]: Single-pass [`LayoutSolver`] with cached [`Rect`]s,
//!   [`RatatuiRenderer`], [`TerminalGuard`], and [`NativeWidget`] / [`CanvasDraw`] escape hatches.
//! - [`events`] & [`focus`]: 3-phase (`Capture -> Target -> Bubble`) [`EventDispatcher`],
//!   contextual [`Keymap`], and [`FocusManager`] traversal stack.
//! - [`theme`], [`overlays`], [`router`], [`forms`], & [`action`]: Reactive [`Theme`] tokens,
//!   focus-trapping [`OverlayManager`], typed [`Router<R>`], [`FormState<T>`], and shared
//!   [`Action`] / [`Validate`] contracts.
//!
//! ## Example
//!
//! ```rust
//! use nyrui_core::component::{Component, ComponentContext, RenderContext};
//! use nyrui_core::id::{Key, NodeKey};
//! use nyrui_core::layout::{Column, Constraint, Rect};
//! use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
//! use nyrui_core::props::Props;
//! use nyrui_core::reactivity::Signal;
//! use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
//! use nyrui_core::runtime::Runtime;
//!
//! #[derive(Copy, Clone, Debug, PartialEq, Eq)]
//! struct CounterProps {
//!     count: Signal<u32>,
//! }
//!
//! impl Props for CounterProps {
//!     fn props_eq(&self, other: &Self) -> bool {
//!         self == other
//!     }
//! }
//!
//! struct Counter;
//!
//! impl Component for Counter {
//!     type Props = CounterProps;
//!     type Message = ();
//!
//!     fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
//!         Self
//!     }
//!
//!     fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
//!         let value = props.count.get(ctx);
//!         Column::new()
//!             .child_with(Constraint::Length(1), TextNode::new(format!("Count: {value}")))
//!             .into_node()
//!     }
//! }
//!
//! let mut runtime = Runtime::new();
//! let count = runtime.reactive_graph.create_signal(1_u32);
//! let root = runtime.mount_root(ComponentDescriptor::of::<Counter>(
//!     CounterProps { count },
//!     NodeKey::Explicit(Key::from("counter")),
//! ));
//! runtime.flush();
//! runtime.layout(root, Rect::new(0, 0, 20, 2));
//!
//! let renderer = RatatuiRenderer::new();
//! let buf = renderer.render_to_buffer(&mut runtime, root, 20, 2).expect("render");
//! assert!(buffer_to_string(&buf).contains("Count: 1"));
//!
//! count.set(&runtime.reactive_graph, 42);
//! runtime.flush();
//! runtime.layout(root, Rect::new(0, 0, 20, 2));
//! let buf = renderer.render_to_buffer(&mut runtime, root, 20, 2).expect("render");
//! assert!(buffer_to_string(&buf).contains("Count: 42"));
//! ```

pub mod action;
pub mod callback;
pub mod clipboard;
pub mod component;
pub mod config;
pub mod events;
pub mod focus;
pub mod forms;
pub mod id;
pub mod layout;
pub mod node;
pub mod overlays;
pub mod props;
pub mod reactivity;
pub mod renderer;
pub mod router;
pub mod runtime;
pub mod theme;

pub use action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, ErrorKind, Validate,
    ValidationErrors,
};
pub use callback::Callback;
pub use clipboard::{Clipboard, ClipboardProvider, MemoryClipboard, OsClipboard};
pub use component::{Component, ComponentContext, RenderContext, ShouldRender};
pub use config::{
    ConfigError, ConfigLayerKind, ConfigLoader, ConfigSource, LoadedConfig, merge_toml_values,
};
pub use events::{
    ChordParseError, DispatchResult, EventContext, EventDispatcher, EventListener, EventPhase,
    EventPropagation, KeyChord, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers,
    KeyResolveContext, KeyScope, Keymap, MouseButton, MouseEvent, MouseEventKind, OverlayLayer,
    UiEvent, ancestor_path, dispatch_event, find_focused_node, hit_test, hit_test_with_overlays,
    is_editing_text, rect_contains_point, resolve_event_target,
};
pub use focus::{
    FocusContext, FocusDirection, FocusError, FocusManager, FocusOptions, FocusTransition,
    collect_focusables, is_in_subtree, is_node_focusable,
};
pub use forms::{FieldMeta, FieldState, FormState, ValidationTrigger, Validator};
pub use id::{Key, NodeId, NodeKey};
pub use layout::{
    Alignment, AxisLayout, Column, Constraint, Container, ContainerLayout, Direction, Flex, Grid,
    GridLayout, GridPlacement, HorizontalAlignment, LayoutKind, LayoutNode, LayoutResult,
    LayoutSolver, Padding, Rect, ResizedNode, Row, ScrollArea, ScrollAreaMsg, ScrollAreaProps,
    ScrollAreaState, SizeConstraints, Spacer, Spacing, SplitPane, SplitPaneMsg, SplitPaneProps,
    SplitPaneState, SplitRects, Stack, StackLayout, VerticalAlignment, ViewportClip,
    clip_buffer_to_viewport, clip_rect_to_viewport, compute_layout, compute_layout_with_dirty,
};
pub use node::{Children, ComponentDescriptor, SlotFn, TextComponent, TextNode, TextProps, UiNode};
pub use overlays::{
    ModalConfig, OverlayEntry, OverlayHandle, OverlayId, OverlayManager, OverlayReconcileResult,
};
pub use props::{Props, SharedStr};
pub use reactivity::{
    Computed, ComputedId, ComputedState, ObserverId, ReactiveContext, ReactiveGraph, Signal,
    SignalError, SignalId,
};
pub use renderer::{
    CanvasDraw, CanvasDrawComponent, CanvasDrawFn, CanvasDrawProps, DrawResult, NativeWidget,
    NativeWidgetComponent, NativeWidgetProps, NativeWidgetRefComponent, RatatuiRenderer,
    TerminalGuard, TerminalGuardConfig, buffer_to_string, install_panic_hook,
    is_panic_hook_installed,
};
pub use router::{
    BeforeLeave, GuardId, HistoryEntry, NavigationContext, NavigationDecision, NavigationKind,
    NavigationOutcome, Routable, Router,
};
pub use runtime::{
    Arena, ArenaError, InstanceNode, MessageQueue, NodeFlags, QueuedMessage, Runtime,
    RuntimeBatchContext, ScheduledNode, Scheduler, TaskTracker, UiMessage, UiReceiver, UiSendError,
    UiSender,
};
pub use theme::{
    BorderSet, ColorCapability, ColorParseError, ComponentStyles, SemanticPalette, Theme,
    ThemeLoadError, format_color, parse_color,
};
