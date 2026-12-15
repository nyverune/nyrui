//! Primary generational arena container and slot management.

use super::instance::InstanceNode;
use super::slot::ArenaSlot;
use crate::action::AppContext;
use crate::id::NodeId;
use crate::overlays::OverlayHandle;
use crate::reactivity::{ReactiveContext, ReactiveGraph, Signal};
use crate::theme::Theme;

use std::any::TypeId;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

/// Single-threaded generational arena storing heterogeneous component instances.
///
/// Implements $O(1)$ allocation, $O(1)$ lookup, and $O(1)$ removal with ABA
/// generational protection (RFC-0001 §6.2).
#[derive(Debug, Default)]
pub struct Arena {
    pub(crate) slots: Vec<ArenaSlot>,
    pub(crate) free_head: Option<u32>,
    pub(crate) len: usize,
    /// Shared reactive graph managing signals and dependency tracking.
    pub reactive_graph: Option<Rc<ReactiveGraph>>,
    /// Active task tracker managing scoped Tokio background tasks.
    pub task_tracker: Option<crate::runtime::task::TaskTracker>,
    /// Cross-thread UI message sender.
    pub ui_sender: Option<crate::runtime::channel::UiSender>,
    /// Local UI message queue supporting `ctx.callback(...)` emission.
    pub message_queue: Option<crate::runtime::message::MessageQueue>,
    /// Shared application context backing `ComponentContext::dispatch`.
    pub app_context: Option<Arc<AppContext>>,
    /// Root reactive theme signal automatically provided to root nodes (**RFC-0001 §11.1**).
    pub theme_signal: Option<Signal<Theme>>,
    /// Shared overlay command handle backing `ctx.overlays()` (**RFC-0001 §9.2**).
    pub overlay_handle: Option<OverlayHandle>,
}

impl Arena {
    /// Creates an empty [`Arena`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free_head: None,
            len: 0,
            reactive_graph: None,
            task_tracker: None,
            ui_sender: None,
            message_queue: None,
            app_context: None,
            theme_signal: None,
            overlay_handle: None,
        }
    }

    /// Creates an empty [`Arena`] with pre-allocated slot capacity.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            free_head: None,
            len: 0,
            reactive_graph: None,
            task_tracker: None,
            ui_sender: None,
            message_queue: None,
            app_context: None,
            theme_signal: None,
            overlay_handle: None,
        }
    }

    /// Creates an [`Arena`] bound to a shared [`ReactiveGraph`].
    #[inline]
    #[must_use]
    pub fn with_reactive_graph(mut self, reactive_graph: Rc<ReactiveGraph>) -> Self {
        self.reactive_graph = Some(reactive_graph);
        self
    }

    /// Attaches a [`ReactiveGraph`] to this arena.
    #[inline]
    pub fn set_reactive_graph(&mut self, reactive_graph: Rc<ReactiveGraph>) {
        self.reactive_graph = Some(reactive_graph);
    }

    /// Returns a reference to the attached [`ReactiveGraph`], if any.
    #[inline]
    #[must_use]
    pub fn reactive_graph(&self) -> Option<&Rc<ReactiveGraph>> {
        self.reactive_graph.as_ref()
    }

    /// Attaches a [`crate::runtime::task::TaskTracker`] to this arena.
    #[inline]
    #[must_use]
    pub fn with_task_tracker(mut self, tracker: crate::runtime::task::TaskTracker) -> Self {
        self.task_tracker = Some(tracker);
        self
    }

    /// Attaches a [`crate::runtime::channel::UiSender`] to this arena.
    #[inline]
    #[must_use]
    pub fn with_ui_sender(mut self, sender: crate::runtime::channel::UiSender) -> Self {
        self.ui_sender = Some(sender);
        self
    }

    /// Attaches a [`crate::runtime::message::MessageQueue`] to this arena.
    #[inline]
    #[must_use]
    pub fn with_message_queue(mut self, queue: crate::runtime::message::MessageQueue) -> Self {
        self.message_queue = Some(queue);
        self
    }

    /// Sets the task tracker on this arena.
    #[inline]
    pub fn set_task_tracker(&mut self, tracker: crate::runtime::task::TaskTracker) {
        self.task_tracker = Some(tracker);
    }

    /// Sets the UI sender on this arena.
    #[inline]
    pub fn set_ui_sender(&mut self, sender: crate::runtime::channel::UiSender) {
        self.ui_sender = Some(sender);
    }

    /// Attaches a shared [`AppContext`] to this arena.
    #[inline]
    #[must_use]
    pub fn with_app_context(mut self, app_context: Arc<AppContext>) -> Self {
        self.app_context = Some(app_context);
        self
    }

    /// Sets the shared [`AppContext`] on this arena.
    #[inline]
    pub fn set_app_context(&mut self, app_context: Arc<AppContext>) {
        self.app_context = Some(app_context);
    }

    /// Returns a reference to the attached [`AppContext`], if any.
    #[inline]
    #[must_use]
    pub fn app_context(&self) -> Option<&Arc<AppContext>> {
        self.app_context.as_ref()
    }

    /// Attaches a root [`Signal<Theme>`] to this arena (**RFC-0001 §11.1**).
    ///
    /// When a root node (`parent_id == None`) is mounted via [`crate::runtime::mount_node`],
    /// this signal is automatically provided on the root node's context map before `create`,
    /// `on_mount`, and initial `render` execute.
    #[inline]
    #[must_use]
    pub fn with_theme_signal(mut self, theme_signal: Signal<Theme>) -> Self {
        self.theme_signal = Some(theme_signal);
        self
    }

    /// Sets the root [`Signal<Theme>`] on this arena.
    #[inline]
    pub fn set_theme_signal(&mut self, theme_signal: Signal<Theme>) {
        self.theme_signal = Some(theme_signal);
    }

    /// Returns the root [`Signal<Theme>`] attached to this arena, if any.
    #[inline]
    #[must_use]
    pub const fn theme_signal(&self) -> Option<Signal<Theme>> {
        self.theme_signal
    }

    /// Attaches a shared [`OverlayHandle`] to this arena (**RFC-0001 §9.2**).
    #[inline]
    #[must_use]
    pub fn with_overlay_handle(mut self, overlay_handle: OverlayHandle) -> Self {
        self.overlay_handle = Some(overlay_handle);
        self
    }

    /// Sets the shared [`OverlayHandle`] on this arena.
    #[inline]
    pub fn set_overlay_handle(&mut self, overlay_handle: OverlayHandle) {
        self.overlay_handle = Some(overlay_handle);
    }

    /// Returns a reference to the attached [`OverlayHandle`], if any.
    #[inline]
    #[must_use]
    pub fn overlay_handle(&self) -> Option<&OverlayHandle> {
        self.overlay_handle.as_ref()
    }

    /// Returns the number of active nodes currently in the arena.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if the arena contains no active nodes.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns `true` if the arena contains an active node matching `id`.
    #[inline]
    #[must_use]
    pub fn contains(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    /// Allocates a new node in the arena using a closure that receives the assigned [`NodeId`].
    pub fn allocate<F>(&mut self, constructor: F) -> NodeId
    where
        F: FnOnce(NodeId) -> InstanceNode,
    {
        if let Some(index) = self.free_head {
            let slot = &mut self.slots[index as usize];
            match slot {
                ArenaSlot::Vacant {
                    generation,
                    next_free,
                } => {
                    let gn = *generation;
                    self.free_head = *next_free;
                    let id = NodeId::new(index, gn);
                    let node = constructor(id);
                    *slot = ArenaSlot::Occupied {
                        generation: gn,
                        node,
                    };
                    self.len += 1;
                    id
                }
                ArenaSlot::Occupied { .. } => unreachable!("corrupt free list in arena"),
            }
        } else {
            let index = self.slots.len() as u32;
            let generation = NonZeroU32::new(1).expect("non-zero initial generation");
            let id = NodeId::new(index, generation);
            let node = constructor(id);
            self.slots.push(ArenaSlot::Occupied { generation, node });
            self.len += 1;
            id
        }
    }

    /// Returns a reference to the [`InstanceNode`] with the matching [`NodeId`].
    #[inline]
    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<&InstanceNode> {
        let slot = self.slots.get(id.index as usize)?;
        match slot {
            ArenaSlot::Occupied { generation, node } if *generation == id.generation => Some(node),
            _ => None,
        }
    }

    /// Returns a mutable reference to the [`InstanceNode`] with the matching [`NodeId`].
    #[inline]
    #[must_use]
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut InstanceNode> {
        let slot = self.slots.get_mut(id.index as usize)?;
        match slot {
            ArenaSlot::Occupied { generation, node } if *generation == id.generation => Some(node),
            _ => None,
        }
    }

    /// Returns the cached layout [`ratatui::layout::Rect`] for `id`, if currently mounted.
    #[inline]
    #[must_use]
    pub fn rect(&self, id: NodeId) -> Option<ratatui::layout::Rect> {
        self.get(id).map(|node| node.rect)
    }

    /// Marks whether node `id` can participate in focus traversal ([`NodeFlags::FOCUSABLE`](crate::runtime::NodeFlags::FOCUSABLE)).
    #[inline]
    pub fn set_focusable(&mut self, id: NodeId, focusable: bool) {
        if let Some(node) = self.get_mut(id) {
            node.flags
                .set(crate::runtime::flags::NodeFlags::FOCUSABLE, focusable);
        }
    }

    /// Marks whether node `id` (and its subtree) is disabled ([`NodeFlags::DISABLED`](crate::runtime::NodeFlags::DISABLED)).
    #[inline]
    pub fn set_disabled(&mut self, id: NodeId, disabled: bool) {
        if let Some(node) = self.get_mut(id) {
            node.flags
                .set(crate::runtime::flags::NodeFlags::DISABLED, disabled);
        }
    }

    /// Marks whether node `id` acts as a logical focus group ([`NodeFlags::FOCUS_GROUP`](crate::runtime::NodeFlags::FOCUS_GROUP)).
    #[inline]
    pub fn set_focus_group(&mut self, id: NodeId, focus_group: bool) {
        if let Some(node) = self.get_mut(id) {
            node.flags
                .set(crate::runtime::flags::NodeFlags::FOCUS_GROUP, focus_group);
        }
    }

    /// Marks whether node `id` is actively editing text ([`NodeFlags::TEXT_INPUT`](crate::runtime::NodeFlags::TEXT_INPUT)).
    #[inline]
    pub fn set_text_input(&mut self, id: NodeId, editing: bool) {
        if let Some(node) = self.get_mut(id) {
            node.flags
                .set(crate::runtime::flags::NodeFlags::TEXT_INPUT, editing);
        }
    }

    /// Sets the explicit `tab_index` priority for node `id` (**RFC-0001 §9.1**).
    #[inline]
    pub fn set_tab_index(&mut self, id: NodeId, tab_index: i16) {
        if let Some(node) = self.get_mut(id) {
            node.tab_index = tab_index;
        }
    }

    /// Returns the `tab_index` of node `id`, if currently mounted.
    #[inline]
    #[must_use]
    pub fn tab_index(&self, id: NodeId) -> Option<i16> {
        self.get(id).map(|node| node.tab_index)
    }

    /// Attaches a typed context value to the node with the matching [`NodeId`].
    pub fn provide_context<T: Clone + 'static>(&self, id: NodeId, value: T) {
        if let Some(node) = self.get(id) {
            node.provide_context(value);
        }
    }

    /// Traverses up the ancestor chain starting from `id` in $O(\text{depth})$
    /// and returns the nearest provided context value of type `T`.
    ///
    /// Checks the starting node `id` first, followed by each parent up to the root.
    /// Returns `None` if no ancestor provides `T`.
    #[must_use]
    pub fn use_context<T: Clone + 'static>(&self, mut curr: NodeId) -> Option<T> {
        let type_id = TypeId::of::<T>();
        loop {
            let node = self.get(curr)?;
            if let Some(boxed) = node.contexts.borrow().get(&type_id) {
                return boxed.downcast_ref::<T>().cloned();
            }
            curr = node.parent?;
        }
    }

    /// Removes a node from the arena, recycling its slot and incrementing its generation.
    pub fn remove(&mut self, id: NodeId) -> Option<InstanceNode> {
        if let Some(g) = &self.reactive_graph {
            g.clear_node_subscriptions(id);
        }

        let slot = self.slots.get_mut(id.index as usize)?;
        match slot {
            ArenaSlot::Occupied { generation, .. } if *generation == id.generation => {
                let next_gen = match generation.get().checked_add(1) {
                    Some(val) => NonZeroU32::new(val).expect("non-zero increment"),
                    None => NonZeroU32::MIN,
                };

                let old_slot = std::mem::replace(
                    slot,
                    ArenaSlot::Vacant {
                        generation: next_gen,
                        next_free: self.free_head,
                    },
                );
                self.free_head = Some(id.index);
                self.len -= 1;

                match old_slot {
                    ArenaSlot::Occupied { node, .. } => Some(node),
                    ArenaSlot::Vacant { .. } => unreachable!(),
                }
            }
            _ => None,
        }
    }

    /// Clears all nodes from the arena, incrementing their generations.
    pub fn clear(&mut self) {
        if let Some(g) = &self.reactive_graph {
            g.clear();
        }

        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if let ArenaSlot::Occupied { generation, .. } = slot {
                let next_gen = match generation.get().checked_add(1) {
                    Some(val) => NonZeroU32::new(val).expect("non-zero increment"),
                    None => NonZeroU32::MIN,
                };
                *slot = ArenaSlot::Vacant {
                    generation: next_gen,
                    next_free: self.free_head,
                };
                self.free_head = Some(idx as u32);
            }
        }
        self.len = 0;
    }

    /// Returns an iterator over all active `(NodeId, &InstanceNode)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &InstanceNode)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| match slot {
                ArenaSlot::Occupied { generation, node } => {
                    Some((NodeId::new(idx as u32, *generation), node))
                }
                ArenaSlot::Vacant { .. } => None,
            })
    }

    /// Returns an iterator over all active `(NodeId, &mut InstanceNode)` pairs.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (NodeId, &mut InstanceNode)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(idx, slot)| match slot {
                ArenaSlot::Occupied { generation, node } => {
                    Some((NodeId::new(idx as u32, *generation), node))
                }
                ArenaSlot::Vacant { .. } => None,
            })
    }
}

impl ReactiveContext for Arena {
    #[inline]
    fn reactive_graph(&self) -> &ReactiveGraph {
        self.reactive_graph
            .as_deref()
            .expect("Arena has no active ReactiveGraph bound")
    }
}
