//! Internal slot storage representations in the generational arena.

use super::instance::InstanceNode;
use std::num::NonZeroU32;

/// Slot in the generational arena storage.
///
/// `InstanceNode` is stored inline rather than boxed to preserve contiguous
/// cache-local arena storage (RFC-0001 §6.2).
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum ArenaSlot {
    Occupied {
        generation: NonZeroU32,
        node: InstanceNode,
    },
    Vacant {
        generation: NonZeroU32,
        next_free: Option<u32>,
    },
}
