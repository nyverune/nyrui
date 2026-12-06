//! Take-and-Restore execution helpers for safe component lifecycle dispatch.

use super::error::ArenaError;
use super::storage::Arena;
use crate::component::{ComponentContext, RenderContext, ShouldRender};
use crate::events::{EventPhase, EventPropagation, UiEvent};
use crate::id::NodeId;
use crate::node::UiNode;
use crate::reactivity::{ObserverId, ReactiveGraph};
use crate::runtime::erased::ErasedComponent;

use ratatui::layout::Rect;
use std::any::Any;
use std::cell::Cell;

impl Arena {
    /// Executes a closure with exclusive access to a component instance, temporarily
    /// taking it out of its arena slot and restoring it immediately upon completion.
    ///
    /// This pattern (RFC-0001 §6.2) enables the closure to access the rest of the [`Arena`]
    /// (e.g. for re-entrant child inspection, parent updates, or tree queries) without
    /// aliasing borrow conflicts, `RefCell` panics, or `unsafe` blocks.
    pub fn with_instance_mut<R>(
        &mut self,
        id: NodeId,
        f: impl FnOnce(&mut Box<dyn ErasedComponent>, &mut Self) -> R,
    ) -> Result<R, ArenaError> {
        let mut instance = match self.get_mut(id) {
            Some(node) => match node.instance.take() {
                Some(inst) => inst,
                None => return Err(ArenaError::ComponentAlreadyBorrowed(id)),
            },
            None => return Err(ArenaError::NodeNotFound(id)),
        };

        // Execute closure with both &mut instance and &mut self accessible
        let result = f(&mut instance, self);

        // Restore instance back into the slot
        if let Some(node) = self.get_mut(id) {
            node.instance = Some(instance);
        }

        Ok(result)
    }

    /// Read-only variant of the Take-and-Restore pattern.
    pub fn with_instance<R>(
        &mut self,
        id: NodeId,
        f: impl FnOnce(&Box<dyn ErasedComponent>, &mut Self) -> R,
    ) -> Result<R, ArenaError> {
        self.with_instance_mut(id, |inst, arena| f(&*inst, arena))
    }

    /// Updates an instance's properties using the Take-and-Restore pattern.
    pub fn update_props(
        &mut self,
        id: NodeId,
        new_props: Box<dyn Any>,
        invalidated: &Cell<bool>,
    ) -> Result<ShouldRender, ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            match instance.update_props_erased(new_props, &mut ctx) {
                Ok(decision) => Ok(decision),
                Err(_) => Err(ArenaError::DowncastFailed),
            }
        })?
    }

    /// Dispatches an action message to an instance using the Take-and-Restore pattern.
    pub fn update(
        &mut self,
        id: NodeId,
        msg: Box<dyn Any>,
        invalidated: &Cell<bool>,
    ) -> Result<ShouldRender, ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            match instance.update_erased(msg, &mut ctx) {
                Ok(decision) => Ok(decision),
                Err(_) => Err(ArenaError::DowncastFailed),
            }
        })?
    }

    /// Renders an instance's visual subtree using the Take-and-Restore pattern.
    ///
    /// Automatically manages reactive dependency tracking:
    /// 1. Clears stale signal subscriptions registered in previous render passes.
    /// 2. Pushes [`ObserverId::Node`]`(id)` onto the reactive tracking stack.
    /// 3. Executes [`crate::component::Component::render`].
    /// 4. Pops the observer and updates [`super::instance::InstanceNode::subscriptions`].
    pub fn render(&mut self, id: NodeId, invalidated: &Cell<bool>) -> Result<UiNode, ArenaError> {
        let graph = self.reactive_graph.clone();

        if let Some(g) = &graph {
            g.clear_node_subscriptions(id);
            if let Some(node) = self.get_mut(id) {
                node.subscriptions.clear();
            }
            g.push_observer(ObserverId::Node(id));
        }

        struct ObserverGuard<'a>(&'a ReactiveGraph);
        impl Drop for ObserverGuard<'_> {
            fn drop(&mut self) {
                self.0.pop_observer();
            }
        }

        let _guard = graph.as_deref().map(ObserverGuard);

        let result = self.with_instance(id, |instance, arena| {
            let ctx = RenderContext::with_arena(id, invalidated, arena);
            instance.render_erased(&ctx)
        });

        drop(_guard);

        if let Some(g) = &graph {
            if result.is_ok() {
                let subs = g.node_subscriptions(id);
                if let Some(node) = self.get_mut(id) {
                    node.subscriptions = subs.into_iter().collect();
                }
            }
        }

        result
    }

    /// Invokes the `on_mount` lifecycle hook using Take-and-Restore.
    pub fn on_mount(&mut self, id: NodeId, invalidated: &Cell<bool>) -> Result<(), ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_mount(&mut ctx);
        })
    }

    /// Invokes the `on_unmount` lifecycle hook using Take-and-Restore.
    pub fn on_unmount(&mut self, id: NodeId, invalidated: &Cell<bool>) -> Result<(), ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_unmount(&mut ctx);
        })
    }

    /// Invokes the `on_focus` lifecycle hook using Take-and-Restore (**RFC-0001 §6.1 & §9.1**).
    pub fn on_focus(&mut self, id: NodeId, invalidated: &Cell<bool>) -> Result<(), ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_focus(&mut ctx);
        })
    }

    /// Invokes the `on_blur` lifecycle hook using Take-and-Restore (**RFC-0001 §6.1 & §9.1**).
    pub fn on_blur(&mut self, id: NodeId, invalidated: &Cell<bool>) -> Result<(), ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_blur(&mut ctx);
        })
    }

    /// Invokes the `on_resize` lifecycle hook using Take-and-Restore when a node's
    /// allocated layout [`Rect`] changes (**RFC-0001 §10.1**).
    pub fn on_resize(
        &mut self,
        id: NodeId,
        old_rect: Rect,
        new_rect: Rect,
        invalidated: &Cell<bool>,
    ) -> Result<(), ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_resize(old_rect, new_rect, &mut ctx);
        })
    }

    /// Invokes the Capture-phase `on_event_capture` hook using Take-and-Restore (**RFC-0001 §8.1**).
    pub fn on_event_capture(
        &mut self,
        id: NodeId,
        event: &UiEvent,
        invalidated: &Cell<bool>,
    ) -> Result<EventPropagation, ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_event_capture(event, &mut ctx)
        })
    }

    /// Invokes the Target or Bubble-phase `on_event` hook using Take-and-Restore (**RFC-0001 §8.1**).
    pub fn on_event(
        &mut self,
        id: NodeId,
        event: &UiEvent,
        phase: EventPhase,
        invalidated: &Cell<bool>,
    ) -> Result<EventPropagation, ArenaError> {
        self.with_instance_mut(id, |instance, arena| {
            let mut ctx = ComponentContext::with_arena(id, invalidated, arena);
            instance.on_event(event, phase, &mut ctx)
        })
    }

    /// Drains and processes all pending messages from the queue, dispatching them
    /// to active components and safely discarding messages targeting unmounted nodes.
    pub fn process_message_queue(
        &mut self,
        queue: &crate::runtime::message::MessageQueue,
        dirty_cell: &Cell<bool>,
    ) -> usize {
        queue.process_messages(self, dirty_cell)
    }
}
