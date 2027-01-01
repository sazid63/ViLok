#![forbid(unsafe_code)]

use std::collections::BTreeSet;

pub const DEFAULT_MAX_NODES: usize = 512;
pub const DEFAULT_MAX_DEPTH: usize = 32;
pub const DEFAULT_MAX_TEXT_BYTES: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A11yRole {
    Window,
    Container,
    Dialog,
    Button,
    TextInput,
    Checkbox,
    Label,
}

impl A11yRole {
    pub fn requires_label(self) -> bool {
        matches!(
            self,
            Self::Dialog | Self::Button | Self::TextInput | Self::Checkbox
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ControlState {
    pub disabled: bool,
    pub checked: Option<bool>,
    pub expanded: Option<bool>,
    pub selected: Option<bool>,
    pub is_modal: bool,
    pub is_private_input: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneNode {
    pub id: NodeId,
    pub role: A11yRole,
    pub label: Option<String>,
    pub description: Option<String>,
    pub raw_value: Option<String>,
    pub state: ControlState,
    pub children: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotLimits {
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_text_bytes: usize,
}

impl Default for SnapshotLimits {
    fn default() -> Self {
        Self {
            max_nodes: DEFAULT_MAX_NODES,
            max_depth: DEFAULT_MAX_DEPTH,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum A11yError {
    DuplicateNodeId(NodeId),
    MissingLabel { node: NodeId, role: A11yRole },
    MissingChildReference { parent: NodeId, child: NodeId },
    NodeLimitExceeded { max_nodes: usize },
    DepthLimitExceeded { node: NodeId, max_depth: usize },
    TextBudgetExceeded { max_text_bytes: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yNode {
    pub id: NodeId,
    pub role: A11yRole,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value_redacted: bool,
    pub public_value: Option<String>,
    pub state: ControlState,
    pub reading_order: usize,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11ySnapshot {
    pub active_modal: Option<NodeId>,
    pub nodes: Vec<A11yNode>,
}

/// Builds a pure, read-only semantic accessibility snapshot from a headless GUI scene.
pub fn build_a11y_snapshot(
    roots: &[NodeId],
    scene_nodes: &[SceneNode],
    limits: &SnapshotLimits,
) -> Result<A11ySnapshot, A11yError> {
    if scene_nodes.len() > limits.max_nodes {
        return Err(A11yError::NodeLimitExceeded {
            max_nodes: limits.max_nodes,
        });
    }

    let mut seen_ids = BTreeSet::new();
    for node in scene_nodes {
        if !seen_ids.insert(node.id) {
            return Err(A11yError::DuplicateNodeId(node.id));
        }
    }

    let find_node = |id: NodeId| scene_nodes.iter().find(|n| n.id == id);

    // Validate child references and required labels upfront.
    for node in scene_nodes {
        if node.role.requires_label()
            && node
                .label
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
        {
            return Err(A11yError::MissingLabel {
                node: node.id,
                role: node.role,
            });
        }
        for &child in &node.children {
            if find_node(child).is_none() {
                return Err(A11yError::MissingChildReference {
                    parent: node.id,
                    child,
                });
            }
        }
    }

    // Locate the last active modal dialog (if any) in deterministic root-to-leaf order.
    let mut active_modal = None;
    let mut scan_stack: Vec<NodeId> = roots.iter().rev().copied().collect();
    let mut scanned = BTreeSet::new();
    while let Some(id) = scan_stack.pop() {
        if scanned.insert(id)
            && let Some(node) = find_node(id)
        {
            if node.role == A11yRole::Dialog && node.state.is_modal {
                active_modal = Some(node.id);
            }
            for &child in node.children.iter().rev() {
                scan_stack.push(child);
            }
        }
    }

    // Traverse from the active modal root (if present) or scene roots otherwise.
    let effective_roots: Vec<NodeId> = match active_modal {
        Some(modal_id) => vec![modal_id],
        None => roots.to_vec(),
    };

    let mut out = Vec::new();
    let mut visited = BTreeSet::new();
    let mut text_bytes = 0usize;
    let mut stack: Vec<(NodeId, usize)> = effective_roots
        .iter()
        .rev()
        .copied()
        .map(|id| (id, 1))
        .collect();

    while let Some((id, depth)) = stack.pop() {
        if depth > limits.max_depth {
            return Err(A11yError::DepthLimitExceeded {
                node: id,
                max_depth: limits.max_depth,
            });
        }
        if !visited.insert(id) {
            continue;
        }
        if out.len() >= limits.max_nodes {
            return Err(A11yError::NodeLimitExceeded {
                max_nodes: limits.max_nodes,
            });
        }

        if let Some(node) = find_node(id) {
            let (value_redacted, public_value) = if node.state.is_private_input {
                (true, None)
            } else {
                (false, node.raw_value.clone())
            };

            let added_bytes = node.label.as_deref().map_or(0, str::len)
                + node.description.as_deref().map_or(0, str::len)
                + public_value.as_deref().map_or(0, str::len);
            text_bytes =
                text_bytes
                    .checked_add(added_bytes)
                    .ok_or(A11yError::TextBudgetExceeded {
                        max_text_bytes: limits.max_text_bytes,
                    })?;
            if text_bytes > limits.max_text_bytes {
                return Err(A11yError::TextBudgetExceeded {
                    max_text_bytes: limits.max_text_bytes,
                });
            }

            let reading_order = out.len();
            out.push(A11yNode {
                id: node.id,
                role: node.role,
                label: node.label.clone(),
                description: node.description.clone(),
                value_redacted,
                public_value,
                state: node.state.clone(),
                reading_order,
                depth,
            });

            for &child in node.children.iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }

    Ok(A11ySnapshot {
        active_modal,
        nodes: out,
    })
}
