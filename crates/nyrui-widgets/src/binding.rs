//! Shared [`FieldBinding`] handle and [`SelectOption`] model for Nyrui form widgets.

use nyrui_core::forms::FieldState;
use nyrui_core::props::SharedStr;

use std::cell::{Ref, RefCell, RefMut};
use std::fmt;
use std::rc::Rc;

/// Shared single-threaded handle binding an interactive widget directly to a
/// [`FieldState<V>`] (**RFC-0001 §11.3**).
///
/// Wraps `Rc<RefCell<FieldState<V>>>` so widgets (`TextInput`, `TextArea`, `Checkbox`,
/// `RadioGroup`, `Select`) satisfy Nyrui's `'static` prop contract while directly updating
/// `value`, `dirty`, `touched`, and running attached validators on user interaction and blur.
pub struct FieldBinding<V: 'static>(Rc<RefCell<FieldState<V>>>);

impl<V: 'static> Clone for FieldBinding<V> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<V: 'static> FieldBinding<V> {
    /// Wraps an owned [`FieldState<V>`] in a shareable [`FieldBinding<V>`].
    #[inline]
    #[must_use]
    pub fn new(state: FieldState<V>) -> Self {
        Self(Rc::new(RefCell::new(state)))
    }

    /// Creates a [`FieldBinding<V>`] from an existing `Rc<RefCell<FieldState<V>>>`.
    #[inline]
    #[must_use]
    pub const fn from_rc(rc: Rc<RefCell<FieldState<V>>>) -> Self {
        Self(rc)
    }

    /// Returns a reference to the underlying `Rc<RefCell<FieldState<V>>>`.
    #[inline]
    #[must_use]
    pub const fn as_rc(&self) -> &Rc<RefCell<FieldState<V>>> {
        &self.0
    }

    /// Immutably borrows the underlying [`FieldState<V>`].
    #[inline]
    #[must_use]
    pub fn borrow(&self) -> Ref<'_, FieldState<V>> {
        self.0.borrow()
    }

    /// Mutably borrows the underlying [`FieldState<V>`].
    #[inline]
    #[must_use]
    pub fn borrow_mut(&self) -> RefMut<'_, FieldState<V>> {
        self.0.borrow_mut()
    }

    /// Returns `true` if the bound field currently holds any validation errors.
    #[inline]
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.0.borrow().has_errors()
    }

    /// Returns `true` if the bound field is marked dirty.
    #[inline]
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.0.borrow().is_dirty()
    }

    /// Returns `true` if the bound field is marked touched.
    #[inline]
    #[must_use]
    pub fn is_touched(&self) -> bool {
        self.0.borrow().is_touched()
    }

    /// Marks the bound field touched and triggers `OnBlur`/`OnChange` validators.
    #[inline]
    pub fn blur(&self) -> bool {
        self.0.borrow_mut().blur()
    }

    /// Returns `true` if both bindings point to the exact same [`FieldState`] allocation.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<V: Clone + 'static> FieldBinding<V> {
    /// Returns a cloned copy of the bound field's current value.
    #[inline]
    #[must_use]
    pub fn value(&self) -> V {
        self.0.borrow().value.clone()
    }

    /// Resets the bound [`FieldState<V>`] back to its initial value.
    #[inline]
    pub fn reset(&self) {
        self.0.borrow_mut().reset();
    }
}

impl<V: PartialEq + 'static> FieldBinding<V> {
    /// Updates the bound [`FieldState<V>`] value, recomputing `dirty` and running `OnChange`
    /// validators when configured.
    #[inline]
    pub fn set_value(&self, value: V) {
        self.0.borrow_mut().set_value(value);
    }
}

impl<V: 'static> From<FieldState<V>> for FieldBinding<V> {
    #[inline]
    fn from(state: FieldState<V>) -> Self {
        Self::new(state)
    }
}

impl<V: 'static> From<Rc<RefCell<FieldState<V>>>> for FieldBinding<V> {
    #[inline]
    fn from(rc: Rc<RefCell<FieldState<V>>>) -> Self {
        Self::from_rc(rc)
    }
}

impl<V: fmt::Debug + 'static> fmt::Debug for FieldBinding<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FieldBinding")
            .field(&*self.0.borrow())
            .finish()
    }
}

/// Typed selectable item used by [`RadioGroup`](crate::RadioGroup) and [`Select`](crate::Select).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption<T> {
    /// Human-readable display label rendered for this choice.
    pub label: SharedStr,
    /// Domain value associated with this choice.
    pub value: T,
    /// Whether this choice is disabled and skipped during keyboard/mouse selection.
    pub disabled: bool,
}

impl<T> SelectOption<T> {
    /// Creates an enabled [`SelectOption`] with `label` and `value`.
    #[inline]
    #[must_use]
    pub fn new(label: impl Into<SharedStr>, value: T) -> Self {
        Self {
            label: label.into(),
            value,
            disabled: false,
        }
    }

    /// Marks whether this option is disabled.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}
