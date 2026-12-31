//! Ergonomic single-line imports for Nyrui applications (`use nyrui::prelude::*;`).
//!
//! Re-exports the most commonly used traits, types, layout primitives, procedural macros,
//! and feature-gated TUI widgets (`feature = "tui"`) and CLI adapters (`feature = "cli"`).

// Core action & validation contracts (RFC-0002 §4)
pub use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, ErrorKind, Validate,
    ValidationErrors,
};

// Component & callback contracts
pub use nyrui_core::callback::Callback;
pub use nyrui_core::clipboard::{Clipboard, ClipboardProvider, MemoryClipboard, OsClipboard};
pub use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
pub use nyrui_core::config::{
    ConfigError, ConfigLayerKind, ConfigLoader, ConfigSource, LoadedConfig, merge_toml_values,
};

// Events & contextual keymaps
pub use nyrui_core::events::{
    EventContext, EventPhase, EventPropagation, KeyChord, KeyCode, KeyEvent, KeyModifiers,
    KeyResolveContext, KeyScope, Keymap, MouseButton, MouseEvent, MouseEventKind, UiEvent,
};

// Focus management
pub use nyrui_core::focus::{FocusDirection, FocusManager, FocusOptions};

// Typed form state & validation
pub use nyrui_core::forms::{FieldMeta, FieldState, FormState, ValidationTrigger, Validator};

// Reconciliation keys & node IDs
pub use nyrui_core::id::{Key, NodeId, NodeKey};

// Layout primitives
pub use nyrui_core::layout::{
    Alignment, Column, Constraint, Container, Direction, Flex, Grid, GridPlacement,
    HorizontalAlignment, Padding, Rect, Row, ScrollArea, SizeConstraints, Spacer, Spacing,
    SplitPane, Stack, VerticalAlignment,
};

// UI tree & slot primitives
pub use nyrui_core::node::{Children, ComponentDescriptor, SlotFn, TextNode, UiNode};

// Modal overlays
pub use nyrui_core::overlays::{ModalConfig, OverlayHandle, OverlayId, OverlayManager};

// Props & strings
pub use nyrui_core::props::{Props, SharedStr};

// Fine-grained reactivity
pub use nyrui_core::reactivity::{Computed, Signal};

// Renderer & Ratatui escape hatches
pub use nyrui_core::renderer::{
    CanvasDraw, NativeWidget, RatatuiRenderer, TerminalGuard, TerminalGuardConfig,
};

// Typed router
pub use nyrui_core::router::{
    BeforeLeave, NavigationContext, NavigationDecision, NavigationKind, NavigationOutcome,
    Routable, Router,
};

// Runtime & async channel bridge
pub use nyrui_core::runtime::{NodeFlags, Runtime, UiMessage, UiSender};

// Semantic theming
pub use nyrui_core::theme::{BorderSet, ColorCapability, ComponentStyles, SemanticPalette, Theme};

// Procedural macros
pub use nyrui_macros::{Props, Validate, action, component, ui};

// Standard TUI widgets (behind `feature = "tui"`)
#[cfg(feature = "tui")]
pub use nyrui_widgets::{
    Checkbox, CommandEntry, CommandPalette, CommandRegistry, DEFAULT_PALETTE_SHORTCUT, DataTable,
    Divider, FieldBinding, KeyHint, Panel, PanelVariant, RadioGroup, Select, SelectOption,
    SortDirection, SortState, StatusBar, TabItem, TableColumn, Tabs, TextArea, TextInput, TreeNode,
    TreeView, VirtualList,
};

// Headless CLI adapter & dual-interface Application router (behind `feature = "cli"`)
#[cfg(feature = "cli")]
pub use clap;
#[cfg(feature = "cli")]
pub use nyrui_cli::{
    Application, CliAction, CliAdapter, CliOutcome, CliOutput, CliRegistry, GlobalOptions,
    OutputFormat, OutputFormatter, TuiLaunchContext,
};
