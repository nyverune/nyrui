//! # Nyrui Widgets
//!
//! Standard interactive primitive and composite TUI widgets built on top of `nyrui-core`.
//!
//! ## Form Input Widgets
//! - [`TextInput`]: Single-line UTF-8 grapheme-cluster text editor with word jumps, selection,
//!   paste handling, placeholder, password masking, direct [`FieldBinding`] /
//!   [`FieldState`](nyrui_core::forms::FieldState) binding, and automatic `NodeFlags::TEXT_INPUT`
//!   suppression for [`Keymap`](nyrui_core::events::Keymap).
//! - [`TextArea`]: Multi-line UTF-8 grapheme-cluster text editor with 2D cursor movement,
//!   word jumps, multi-line selection, paste handling, optional line-number gutter, and
//!   automatic `NodeFlags::TEXT_INPUT` suppression.
//! - [`Checkbox`]: Keyboard (`Space`/`Enter`) and mouse toggle bound to `FieldState<bool>`.
//! - [`RadioGroup<T>`]: Vertical/horizontal single-choice selector bound to `FieldState<T>`
//!   or `FieldState<Option<T>>`.
//! - [`Select<T>`]: Expandable dropdown selector with keyboard/mouse navigation bound to
//!   `FieldState<T>` or `FieldState<Option<T>>`.
//!
//! ## Data Presentation & Navigation Widgets
//! - [`VirtualList<T>`]: Windowed virtualized list that mounts and renders only visible viewport
//!   rows via [`SlotFn<T>`](nyrui_core::node::SlotFn) templates with full keyboard/mouse scrolling.
//! - [`DataTable<T>`]: Windowed virtualized table supporting column sorting, keyboard/mouse row
//!   navigation, default cell accessors, and custom [`SlotFn<T>`](nyrui_core::node::SlotFn) row
//!   templates.
//! - [`Tabs`]: Horizontal tab strip with keyboard (`Left`/`Right`/`1..=9`) and mouse switching.
//! - [`TreeView<T>`]: Collapsible hierarchical tree with expand/collapse, parent jumping, and
//!   windowed vertical scrolling.
//! - [`StatusBar`]: Bottom metadata and contextual [`Keymap`](nyrui_core::events::Keymap) hint bar
//!   honoring scope precedence and text-editing suppression.
//!
//! ## Composite Overlay Widgets
//! - [`CommandPalette`]: Focus-trapping modal overlay opened via `Ctrl+P` (or custom
//!   [`Keymap`](nyrui_core::events::Keymap) chord) with live fuzzy matching over registered
//!   commands and [`Action`](nyrui_core::action::Action) metadata, right-aligned keybinding
//!   hints, and `Enter` dispatch.

pub mod binding;
pub mod checkbox;
pub mod command_palette;
pub mod data_table;
pub mod editor;
pub mod radio_group;
pub mod select;
pub mod status_bar;
pub mod tabs;
pub mod text_area;
pub mod text_input;
pub mod tree_view;
pub mod virtual_list;

pub use binding::{FieldBinding, SelectOption};
pub use checkbox::{Checkbox, CheckboxComponent, CheckboxMsg, CheckboxProps};
pub use command_palette::{
    CommandEntry, CommandPalette, CommandPaletteComponent, CommandPaletteMsg, CommandPaletteProps,
    CommandRegistry, DEFAULT_PALETTE_SHORTCUT, FuzzyMatch, ScoredCommand, filter_commands,
    fuzzy_match,
};
pub use data_table::{
    DataTable, DataTableComponent, DataTableMsg, DataTableProps, SortDirection, SortState,
    TableColumn,
};
pub use editor::{Cursor2D, MultiLineBuffer, SingleLineBuffer};
pub use radio_group::{RadioGroup, RadioGroupComponent, RadioGroupMsg, RadioGroupProps};
pub use select::{Select, SelectComponent, SelectMsg, SelectProps};
pub use status_bar::{
    KeyHint, StatusBar, StatusBarComponent, StatusBarProps, format_key_chord, hints_from_keymap,
};
pub use tabs::{TabItem, Tabs, TabsComponent, TabsMsg, TabsProps};
pub use text_area::{TextArea, TextAreaComponent, TextAreaMsg, TextAreaProps};
pub use text_input::{
    DEFAULT_MASK_CHAR, TextInput, TextInputComponent, TextInputMsg, TextInputProps,
};
pub use tree_view::{TreeNode, TreeView, TreeViewComponent, TreeViewMsg, TreeViewProps};
pub use virtual_list::{VirtualList, VirtualListComponent, VirtualListMsg, VirtualListProps};
