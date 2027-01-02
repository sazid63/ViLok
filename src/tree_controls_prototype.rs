#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_MAX_NODES: usize = 1024;
pub const DEFAULT_MAX_DEPTH: usize = 64;
pub const DEFAULT_MAX_WORK: usize = 4096;
/// Maximum UTF-8 byte length permitted for a single node label before copying into the tree.
pub const DEFAULT_MAX_LABEL_BYTES: usize = 256;
/// Maximum cumulative UTF-8 byte length permitted across all node labels in a tree.
pub const DEFAULT_MAX_TOTAL_LABEL_BYTES: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

/// Hard bounds enforced before storing node labels or traversing the tree.
///
/// `max_nodes` alone does not bound text storage, so `max_label_bytes` and
/// `max_total_label_bytes` cap per-node and cumulative UTF-8 label bytes before cloning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeLimits {
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_work: usize,
    pub max_label_bytes: usize,
    pub max_total_label_bytes: usize,
}

impl Default for TreeLimits {
    fn default() -> Self {
        Self {
            max_nodes: DEFAULT_MAX_NODES,
            max_depth: DEFAULT_MAX_DEPTH,
            max_work: DEFAULT_MAX_WORK,
            max_label_bytes: DEFAULT_MAX_LABEL_BYTES,
            max_total_label_bytes: DEFAULT_MAX_TOTAL_LABEL_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSpec {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub label: String,
    pub expanded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    ArrowUp,
    ArrowDown,
    ArrowRight,
    ArrowLeft,
    Home,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeError {
    DuplicateNodeId(NodeId),
    MissingParent {
        node: NodeId,
        parent: NodeId,
    },
    CycleDetected(NodeId),
    UnknownNode(NodeId),
    NodeLimitExceeded {
        max_nodes: usize,
    },
    LabelTooLarge {
        node: NodeId,
        found_bytes: usize,
        max_label_bytes: usize,
    },
    TotalLabelBytesExceeded {
        found_bytes: usize,
        max_total_label_bytes: usize,
    },
    DepthLimitExceeded {
        node: NodeId,
        max_depth: usize,
    },
    WorkLimitExceeded {
        max_work: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TreeNode {
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    label: String,
    expanded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeControl {
    limits: TreeLimits,
    nodes: BTreeMap<NodeId, TreeNode>,
    roots: Vec<NodeId>,
    focused: Option<NodeId>,
    selected: Option<NodeId>,
}

impl TreeControl {
    pub fn new(specs: &[NodeSpec], limits: TreeLimits) -> Result<Self, TreeError> {
        if specs.len() > limits.max_nodes {
            return Err(TreeError::NodeLimitExceeded {
                max_nodes: limits.max_nodes,
            });
        }

        let mut work = 0usize;
        let mut total_label_bytes = 0usize;
        let mut nodes: BTreeMap<NodeId, TreeNode> = BTreeMap::new();

        for spec in specs {
            Self::tick_work(&mut work, limits.max_work)?;
            if nodes.contains_key(&spec.id) {
                return Err(TreeError::DuplicateNodeId(spec.id));
            }

            // Bound label bytes BEFORE cloning text into the tree.
            let label_bytes = spec.label.len();
            if label_bytes > limits.max_label_bytes {
                return Err(TreeError::LabelTooLarge {
                    node: spec.id,
                    found_bytes: label_bytes,
                    max_label_bytes: limits.max_label_bytes,
                });
            }
            total_label_bytes = total_label_bytes.checked_add(label_bytes).ok_or(
                TreeError::TotalLabelBytesExceeded {
                    found_bytes: usize::MAX,
                    max_total_label_bytes: limits.max_total_label_bytes,
                },
            )?;
            if total_label_bytes > limits.max_total_label_bytes {
                return Err(TreeError::TotalLabelBytesExceeded {
                    found_bytes: total_label_bytes,
                    max_total_label_bytes: limits.max_total_label_bytes,
                });
            }

            nodes.insert(
                spec.id,
                TreeNode {
                    parent: spec.parent,
                    children: Vec::new(),
                    label: spec.label.clone(),
                    expanded: spec.expanded,
                },
            );
        }

        let mut roots = Vec::new();
        let ids: Vec<NodeId> = specs.iter().map(|s| s.id).collect();
        for id in ids {
            Self::tick_work(&mut work, limits.max_work)?;
            let parent = nodes.get(&id).and_then(|n| n.parent);
            match parent {
                None => roots.push(id),
                Some(pid) => {
                    if pid == id {
                        return Err(TreeError::CycleDetected(id));
                    }
                    if !nodes.contains_key(&pid) {
                        return Err(TreeError::MissingParent {
                            node: id,
                            parent: pid,
                        });
                    }
                    if let Some(pnode) = nodes.get_mut(&pid) {
                        pnode.children.push(id);
                    }
                }
            }
        }

        // Validate acyclicity and max depth from every node upward.
        for &id in nodes.keys() {
            let mut seen = BTreeSet::new();
            let mut curr = Some(id);
            let mut depth = 0usize;
            while let Some(nid) = curr {
                Self::tick_work(&mut work, limits.max_work)?;
                if !seen.insert(nid) {
                    return Err(TreeError::CycleDetected(nid));
                }
                depth += 1;
                if depth > limits.max_depth {
                    return Err(TreeError::DepthLimitExceeded {
                        node: id,
                        max_depth: limits.max_depth,
                    });
                }
                curr = nodes.get(&nid).and_then(|n| n.parent);
            }
        }

        let initial_focus = roots.first().copied();
        Ok(Self {
            limits,
            nodes,
            roots,
            focused: initial_focus,
            selected: initial_focus,
        })
    }

    fn tick_work(work: &mut usize, max_work: usize) -> Result<(), TreeError> {
        *work = work
            .checked_add(1)
            .ok_or(TreeError::WorkLimitExceeded { max_work })?;
        if *work > max_work {
            return Err(TreeError::WorkLimitExceeded { max_work });
        }
        Ok(())
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    pub fn selected(&self) -> Option<NodeId> {
        self.selected
    }

    pub fn label(&self, id: NodeId) -> Option<&str> {
        self.nodes.get(&id).map(|n| n.label.as_str())
    }

    pub fn is_expanded(&self, id: NodeId) -> Result<bool, TreeError> {
        self.nodes
            .get(&id)
            .map(|n| n.expanded)
            .ok_or(TreeError::UnknownNode(id))
    }

    pub fn visible_order(&self) -> Result<Vec<NodeId>, TreeError> {
        let mut out = Vec::new();
        let mut work = 0usize;
        let mut stack: Vec<(NodeId, usize)> =
            self.roots.iter().rev().copied().map(|id| (id, 1)).collect();

        while let Some((id, depth)) = stack.pop() {
            Self::tick_work(&mut work, self.limits.max_work)?;
            if depth > self.limits.max_depth {
                return Err(TreeError::DepthLimitExceeded {
                    node: id,
                    max_depth: self.limits.max_depth,
                });
            }
            if let Some(node) = self.nodes.get(&id) {
                out.push(id);
                if node.expanded {
                    for &child in node.children.iter().rev() {
                        stack.push((child, depth + 1));
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn set_expanded(&mut self, id: NodeId, expanded: bool) -> Result<(), TreeError> {
        let node = self.nodes.get_mut(&id).ok_or(TreeError::UnknownNode(id))?;
        node.expanded = expanded;

        if !expanded {
            let visible = self.visible_order()?;
            let fallback = if visible.contains(&id) {
                Some(id)
            } else {
                visible.first().copied()
            };
            if let Some(f) = self.focused
                && !visible.contains(&f)
            {
                self.focused = fallback;
            }
            if let Some(s) = self.selected
                && !visible.contains(&s)
            {
                self.selected = fallback;
            }
        }
        Ok(())
    }

    pub fn select(&mut self, id: NodeId) -> Result<(), TreeError> {
        if !self.nodes.contains_key(&id) {
            return Err(TreeError::UnknownNode(id));
        }
        let visible = self.visible_order()?;
        if !visible.contains(&id) {
            return Err(TreeError::UnknownNode(id));
        }
        self.selected = Some(id);
        self.focused = Some(id);
        Ok(())
    }

    pub fn remove_subtree(&mut self, id: NodeId) -> Result<(), TreeError> {
        if !self.nodes.contains_key(&id) {
            return Err(TreeError::UnknownNode(id));
        }

        let visible_before = self.visible_order()?;
        let fallback_before = visible_before
            .iter()
            .position(|&x| x == id)
            .and_then(|pos| pos.checked_sub(1).map(|i| visible_before[i]));
        let parent_id = self.nodes.get(&id).and_then(|n| n.parent);

        // Collect subtree nodes with work budget.
        let mut work = 0usize;
        let mut to_remove = BTreeSet::new();
        let mut stack = vec![id];
        while let Some(curr) = stack.pop() {
            Self::tick_work(&mut work, self.limits.max_work)?;
            if to_remove.insert(curr)
                && let Some(node) = self.nodes.get(&curr)
            {
                for &child in &node.children {
                    stack.push(child);
                }
            }
        }

        // Detach from parent or roots.
        match parent_id {
            Some(pid) => {
                if let Some(pnode) = self.nodes.get_mut(&pid) {
                    pnode.children.retain(|&c| c != id);
                }
            }
            None => self.roots.retain(|&r| r != id),
        }

        for rid in &to_remove {
            self.nodes.remove(rid);
        }

        let visible_after = self.visible_order()?;
        let recover = |current: Option<NodeId>| -> Option<NodeId> {
            match current {
                Some(c) if visible_after.contains(&c) => Some(c),
                _ => {
                    if let Some(pid) = parent_id
                        && visible_after.contains(&pid)
                    {
                        return Some(pid);
                    }
                    if let Some(prev) = fallback_before
                        && visible_after.contains(&prev)
                    {
                        return Some(prev);
                    }
                    visible_after.first().copied()
                }
            }
        };

        self.focused = recover(self.focused);
        self.selected = recover(self.selected);
        Ok(())
    }

    pub fn handle_key(&mut self, key: TreeKey) -> Result<Option<NodeId>, TreeError> {
        let visible = self.visible_order()?;
        if visible.is_empty() {
            self.focused = None;
            self.selected = None;
            return Ok(None);
        }

        let current_idx = self
            .focused
            .and_then(|f| visible.iter().position(|&id| id == f))
            .unwrap_or(0);
        let current_id = visible[current_idx];

        let next_focus = match key {
            TreeKey::ArrowUp => visible[current_idx.saturating_sub(1)],
            TreeKey::ArrowDown => visible[(current_idx + 1).min(visible.len() - 1)],
            TreeKey::Home => visible[0],
            TreeKey::End => visible[visible.len() - 1],
            TreeKey::ArrowRight => {
                let (has_children, is_expanded, first_child) = self
                    .nodes
                    .get(&current_id)
                    .map(|n| {
                        (
                            !n.children.is_empty(),
                            n.expanded,
                            n.children.first().copied(),
                        )
                    })
                    .unwrap_or((false, false, None));
                if has_children && !is_expanded {
                    self.set_expanded(current_id, true)?;
                    current_id
                } else if let Some(child) = first_child {
                    if is_expanded { child } else { current_id }
                } else {
                    current_id
                }
            }
            TreeKey::ArrowLeft => {
                let (is_expanded, has_children, parent) = self
                    .nodes
                    .get(&current_id)
                    .map(|n| (n.expanded, !n.children.is_empty(), n.parent))
                    .unwrap_or((false, false, None));
                if has_children && is_expanded {
                    self.set_expanded(current_id, false)?;
                    current_id
                } else if let Some(pid) = parent {
                    pid
                } else {
                    current_id
                }
            }
        };

        self.focused = Some(next_focus);
        self.selected = Some(next_focus);
        Ok(self.focused)
    }
}
