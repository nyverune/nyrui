//! # Nyrui Core
//!
//! Core runtime primitives, generational arena storage, reconciliation algorithms,
//! reactivity, and layout contracts for the Nyrui declarative TUI framework.

pub mod action;
pub mod callback;
pub mod component;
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
pub use component::{Component, ComponentContext, RenderContext, ShouldRender};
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
