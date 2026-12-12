use nyrui_core::layout::{Column, Padding, Row, Spacer};
use nyrui_core::node::{SlotFn, TextNode, UiNode};
use nyrui_core::props::SharedStr;
use nyrui_macros::{Props, component, ui};

#[derive(Props, Clone, Debug, PartialEq)]
struct CardProps {
    pub title: SharedStr,
    #[prop(default = false)]
    pub highlighted: bool,
    #[prop(optional)]
    pub subtitle: Option<SharedStr>,
}

#[component]
fn Badge(label: SharedStr, #[prop(default = false)] active: bool) -> UiNode {
    ui! {
        TextNode(if active { format!("* {label}") } else { label.to_string() })
    }
}

#[component]
fn List(items: Vec<SharedStr>, slot_row: SlotFn<SharedStr>) -> UiNode {
    let mut col = Column::new();
    for item in &items {
        col = col.child(slot_row.render(item));
    }
    col.into_node()
}

struct Panel {
    header: Option<UiNode>,
    body: Option<UiNode>,
}

impl Panel {
    fn new() -> Self {
        Self {
            header: None,
            body: None,
        }
    }

    fn slot_header(mut self, node: impl Into<UiNode>) -> Self {
        self.header = Some(node.into());
        self
    }

    fn slot_body(mut self, node: impl Into<UiNode>) -> Self {
        self.body = Some(node.into());
        self
    }

    fn into_node(self) -> UiNode {
        let mut col = Column::new();
        if let Some(h) = self.header {
            col = col.child(h);
        }
        if let Some(b) = self.body {
            col = col.child(b);
        }
        col.into_node()
    }
}

fn main() {
    let props = CardProps::builder().title("Valid").build();
    assert_eq!(props.title.as_str(), "Valid");
    assert!(!props.highlighted);
    assert!(props.subtitle.is_none());

    let show = true;
    let items = vec![SharedStr::from("One"), SharedStr::from("Two")];

    let _tree: UiNode = ui! {
        Column(spacing: 1, padding: Padding::horizontal(1), key: "root") {
            Panel {
                slot header {
                    TextNode("Title")
                }
                slot body {
                    if show {
                        Badge(label: "Ready", active: true)
                    } else {
                        Badge(label: "Idle")
                    }
                }
            }
            List(items: items) {
                slot row |item: &SharedStr| {
                    Row {
                        TextNode(item.clone())
                        Spacer
                    }
                }
            }
        }
    };
}
