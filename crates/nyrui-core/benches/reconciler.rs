//! Criterion reconciliation and reactivity benchmarks for `nyrui-core`:
//!
//! 1. **Initial mount of a 1,000-node component tree** (`mount_1000_node_tree`)
//! 2. **Single-signal granular update inside a 1,000-node tree**
//!    (`single_signal_granular_update_1000_nodes`)
//! 3. **Keyed permutation of a 500-item list** (`keyed_permutation_500_items`)

use criterion::{Criterion, criterion_group, criterion_main};
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::Props;
use nyrui_core::reactivity::Signal;
use nyrui_core::runtime::Runtime;
use std::hint::black_box;

// -----------------------------------------------------------------------------
// Benchmark Components
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct LeafProps {
    id: u64,
    watched_signal: Option<Signal<u64>>,
}

impl Props for LeafProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct LeafComponent {
    renders: u64,
}

impl Component for LeafComponent {
    type Props = LeafProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self { renders: 0 }
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let value = props
            .watched_signal
            .map_or(props.id, |sig| sig.get(ctx).wrapping_add(self.renders));
        black_box(value);
        UiNode::empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GroupProps {
    start: u64,
    count: u64,
    watched_index: Option<u64>,
    watched_signal: Option<Signal<u64>>,
}

impl Props for GroupProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct GroupComponent;

impl Component for GroupComponent {
    type Props = GroupProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        let mut children = Vec::with_capacity(props.count as usize);
        for offset in 0..props.count {
            let id = props.start + offset;
            let signal = if props.watched_index == Some(id) {
                props.watched_signal
            } else {
                None
            };
            children.push(
                UiNode::component_of::<LeafComponent>(LeafProps {
                    id,
                    watched_signal: signal,
                })
                .with_key(Key::from(id)),
            );
        }
        UiNode::Fragment(children)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeRootProps {
    groups: u64,
    leaves_per_group: u64,
    watched_index: Option<u64>,
    watched_signal: Option<Signal<u64>>,
}

impl Props for TreeRootProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct TreeRootComponent;

impl Component for TreeRootComponent {
    type Props = TreeRootProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        let mut children = Vec::with_capacity(props.groups as usize);
        for group_idx in 0..props.groups {
            let start = group_idx * props.leaves_per_group;
            children.push(
                UiNode::component_of::<GroupComponent>(GroupProps {
                    start,
                    count: props.leaves_per_group,
                    watched_index: props.watched_index,
                    watched_signal: props.watched_signal,
                })
                .with_key(Key::from(group_idx)),
            );
        }
        UiNode::Fragment(children)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct KeyedListProps {
    order: Signal<Vec<u64>>,
}

impl Props for KeyedListProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct KeyedListComponent;

impl Component for KeyedListComponent {
    type Props = KeyedListProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn update(&mut self, _msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        ShouldRender::No
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let items = props.order.get(ctx);
        let mut children = Vec::with_capacity(items.len());
        for id in items {
            children.push(
                UiNode::component_of::<LeafComponent>(LeafProps {
                    id,
                    watched_signal: None,
                })
                .with_key(Key::from(id)),
            );
        }
        UiNode::Fragment(children)
    }
}

// -----------------------------------------------------------------------------
// Benchmarks
// -----------------------------------------------------------------------------

fn mount_1000_node_tree(c: &mut Criterion) {
    // 1 root + 19 groups + (19 * 52 - 8) => use 1 root + 20 groups + 979 leaves, or
    // cleanly: 1 root + 19 groups * 52 leaves = 1 + 19 + 988 = 1,008 nodes;
    // even exact: 1 root + 11 groups * 90 leaves + 9 = wait: 1 + 9 + 990 = 1,000 exact nodes!
    const GROUPS: u64 = 9;
    const LEAVES_PER_GROUP: u64 = 110;

    c.bench_function("reconciler/mount_1000_node_tree", |b| {
        b.iter(|| {
            let mut runtime = Runtime::new();
            let desc = ComponentDescriptor::of::<TreeRootComponent>(
                TreeRootProps {
                    groups: GROUPS,
                    leaves_per_group: LEAVES_PER_GROUP,
                    watched_index: None,
                    watched_signal: None,
                },
                NodeKey::Explicit(Key::from("bench-root")),
            );
            let root = runtime.mount_root(desc);
            runtime.flush();
            debug_assert_eq!(runtime.arena.len(), 1_000);
            black_box((root, runtime.arena.len()))
        });
    });
}

fn single_signal_granular_update_1000_nodes(c: &mut Criterion) {
    const GROUPS: u64 = 9;
    const LEAVES_PER_GROUP: u64 = 110;
    const TARGET_LEAF: u64 = 543;

    let mut runtime = Runtime::new();
    let target_signal = runtime.reactive_graph.create_signal(0_u64);
    let desc = ComponentDescriptor::of::<TreeRootComponent>(
        TreeRootProps {
            groups: GROUPS,
            leaves_per_group: LEAVES_PER_GROUP,
            watched_index: Some(TARGET_LEAF),
            watched_signal: Some(target_signal),
        },
        NodeKey::Explicit(Key::from("bench-root")),
    );
    let _root = runtime.mount_root(desc);
    runtime.flush();
    assert_eq!(runtime.arena.len(), 1_000);

    let mut tick: u64 = 1;
    c.bench_function("reconciler/single_signal_granular_update_1000_nodes", |b| {
        b.iter(|| {
            tick = tick.wrapping_add(1);
            target_signal.set(&runtime.reactive_graph, black_box(tick));
            runtime.flush();
            black_box(runtime.arena.len())
        });
    });
}

fn build_deterministic_permutation(len: usize, seed: u64) -> Vec<u64> {
    let mut items: Vec<u64> = (0..len as u64).collect();
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1);
    for i in (1..items.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let j = (state as usize) % (i + 1);
        items.swap(i, j);
    }
    items
}

fn keyed_permutation_500_items(c: &mut Criterion) {
    const ITEM_COUNT: usize = 500;

    let perm_a = build_deterministic_permutation(ITEM_COUNT, 17);
    let perm_b = build_deterministic_permutation(ITEM_COUNT, 42);
    let perm_c: Vec<u64> = (0..ITEM_COUNT as u64).rev().collect();
    let permutations = [perm_a, perm_b, perm_c];

    let mut runtime = Runtime::new();
    let order_signal = runtime
        .reactive_graph
        .create_signal((0..ITEM_COUNT as u64).collect::<Vec<u64>>());
    let desc = ComponentDescriptor::of::<KeyedListComponent>(
        KeyedListProps {
            order: order_signal,
        },
        NodeKey::Explicit(Key::from("bench-keyed-list")),
    );
    let _root = runtime.mount_root(desc);
    runtime.flush();
    assert_eq!(runtime.arena.len(), ITEM_COUNT + 1);

    let mut idx = 0usize;
    c.bench_function("reconciler/keyed_permutation_500_items", |b| {
        b.iter(|| {
            let next_order = permutations[idx % permutations.len()].clone();
            idx = idx.wrapping_add(1);
            order_signal.set(&runtime.reactive_graph, black_box(next_order));
            runtime.flush();
            black_box(runtime.arena.len())
        });
    });
}

criterion_group!(
    reconciler_benches,
    mount_1000_node_tree,
    single_signal_granular_update_1000_nodes,
    keyed_permutation_500_items
);
criterion_main!(reconciler_benches);
