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

pub mod binding;
pub mod checkbox;
pub mod editor;
pub mod radio_group;
pub mod select;
pub mod text_area;
pub mod text_input;

pub use binding::{FieldBinding, SelectOption};
pub use checkbox::{Checkbox, CheckboxComponent, CheckboxMsg, CheckboxProps};
pub use editor::{Cursor2D, MultiLineBuffer, SingleLineBuffer};
pub use radio_group::{RadioGroup, RadioGroupComponent, RadioGroupMsg, RadioGroupProps};
pub use select::{Select, SelectComponent, SelectMsg, SelectProps};
pub use text_area::{TextArea, TextAreaComponent, TextAreaMsg, TextAreaProps};
pub use text_input::{
    DEFAULT_MASK_CHAR, TextInput, TextInputComponent, TextInputMsg, TextInputProps,
};
