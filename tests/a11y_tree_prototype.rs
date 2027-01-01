#![forbid(unsafe_code)]

#[path = "../src/a11y_tree_prototype.rs"]
mod a11y_tree_prototype;

use a11y_tree_prototype::{
    A11yError, A11yRole, ControlState, NodeId, SceneNode, SnapshotLimits, build_a11y_snapshot,
};

fn node(
    id: u64,
    role: A11yRole,
    label: Option<&str>,
    description: Option<&str>,
    raw_value: Option<&str>,
    state: ControlState,
    children: Vec<u64>,
) -> SceneNode {
    SceneNode {
        id: NodeId(id),
        role,
        label: label.map(str::to_string),
        description: description.map(str::to_string),
        raw_value: raw_value.map(str::to_string),
        state,
        children: children.into_iter().map(NodeId).collect(),
    }
}

#[test]
fn nested_containers_produce_stable_logical_reading_order() {
    let scene = vec![
        node(
            1,
            A11yRole::Window,
            Some("Main"),
            None,
            None,
            ControlState::default(),
            vec![2, 5],
        ),
        node(
            2,
            A11yRole::Container,
            Some("Header"),
            None,
            None,
            ControlState::default(),
            vec![3, 4],
        ),
        node(
            3,
            A11yRole::Label,
            Some("Title"),
            Some("App title"),
            None,
            ControlState::default(),
            vec![],
        ),
        node(
            4,
            A11yRole::Button,
            Some("Save"),
            Some("Save changes"),
            None,
            ControlState {
                disabled: true,
                checked: Some(false),
                expanded: Some(true),
                selected: Some(true),
                is_modal: false,
                is_private_input: false,
            },
            vec![],
        ),
        node(
            5,
            A11yRole::Checkbox,
            Some("Remember me"),
            None,
            None,
            ControlState::default(),
            vec![],
        ),
    ];

    let snap = build_a11y_snapshot(&[NodeId(1)], &scene, &SnapshotLimits::default()).unwrap();
    assert_eq!(snap.active_modal, None);
    let ids: Vec<NodeId> = snap.nodes.iter().map(|n| n.id).collect();
    assert_eq!(
        ids,
        vec![NodeId(1), NodeId(2), NodeId(3), NodeId(4), NodeId(5)]
    );
    assert_eq!(snap.nodes[3].reading_order, 3);
    assert!(snap.nodes[3].state.disabled);
    assert_eq!(snap.nodes[2].depth, 3);
}

#[test]
fn rejects_duplicate_ids_missing_labels_and_missing_children() {
    let dup = vec![
        node(
            1,
            A11yRole::Label,
            Some("A"),
            None,
            None,
            ControlState::default(),
            vec![],
        ),
        node(
            1,
            A11yRole::Label,
            Some("B"),
            None,
            None,
            ControlState::default(),
            vec![],
        ),
    ];
    assert_eq!(
        build_a11y_snapshot(&[NodeId(1)], &dup, &SnapshotLimits::default()),
        Err(A11yError::DuplicateNodeId(NodeId(1)))
    );

    let missing_label = vec![node(
        2,
        A11yRole::Button,
        Some("   "),
        None,
        None,
        ControlState::default(),
        vec![],
    )];
    assert_eq!(
        build_a11y_snapshot(&[NodeId(2)], &missing_label, &SnapshotLimits::default()),
        Err(A11yError::MissingLabel {
            node: NodeId(2),
            role: A11yRole::Button,
        })
    );

    let missing_child = vec![node(
        3,
        A11yRole::Container,
        Some("C"),
        None,
        None,
        ControlState::default(),
        vec![99],
    )];
    assert_eq!(
        build_a11y_snapshot(&[NodeId(3)], &missing_child, &SnapshotLimits::default()),
        Err(A11yError::MissingChildReference {
            parent: NodeId(3),
            child: NodeId(99),
        })
    );
}

#[test]
fn modal_visibility_excludes_background_nodes() {
    let scene = vec![
        node(
            1,
            A11yRole::Window,
            Some("App"),
            None,
            None,
            ControlState::default(),
            vec![2, 3],
        ),
        node(
            2,
            A11yRole::Button,
            Some("Background"),
            None,
            None,
            ControlState::default(),
            vec![],
        ),
        node(
            3,
            A11yRole::Dialog,
            Some("Confirm"),
            Some("Modal dialog"),
            None,
            ControlState {
                is_modal: true,
                ..ControlState::default()
            },
            vec![4],
        ),
        node(
            4,
            A11yRole::Button,
            Some("OK"),
            None,
            None,
            ControlState::default(),
            vec![],
        ),
    ];

    let snap = build_a11y_snapshot(&[NodeId(1)], &scene, &SnapshotLimits::default()).unwrap();
    assert_eq!(snap.active_modal, Some(NodeId(3)));
    let ids: Vec<NodeId> = snap.nodes.iter().map(|n| n.id).collect();
    assert_eq!(ids, vec![NodeId(3), NodeId(4)]);
}

#[test]
fn private_input_values_are_redacted() {
    let scene = vec![
        node(
            1,
            A11yRole::TextInput,
            Some("Password"),
            None,
            Some("s3cr3t-password"),
            ControlState {
                is_private_input: true,
                ..ControlState::default()
            },
            vec![],
        ),
        node(
            2,
            A11yRole::TextInput,
            Some("Username"),
            None,
            Some("soham"),
            ControlState::default(),
            vec![],
        ),
    ];

    let snap =
        build_a11y_snapshot(&[NodeId(1), NodeId(2)], &scene, &SnapshotLimits::default()).unwrap();
    assert!(snap.nodes[0].value_redacted);
    assert_eq!(snap.nodes[0].public_value, None);
    assert!(!snap.nodes[1].value_redacted);
    assert_eq!(snap.nodes[1].public_value.as_deref(), Some("soham"));
}

#[test]
fn enforces_node_depth_and_text_budget_limits() {
    let scene = vec![
        node(
            1,
            A11yRole::Window,
            Some("Root"),
            None,
            None,
            ControlState::default(),
            vec![2],
        ),
        node(
            2,
            A11yRole::Container,
            Some("Inner"),
            None,
            None,
            ControlState::default(),
            vec![3],
        ),
        node(
            3,
            A11yRole::Label,
            Some("Long text payload"),
            None,
            None,
            ControlState::default(),
            vec![],
        ),
    ];

    assert_eq!(
        build_a11y_snapshot(
            &[NodeId(1)],
            &scene,
            &SnapshotLimits {
                max_nodes: 2,
                ..SnapshotLimits::default()
            },
        ),
        Err(A11yError::NodeLimitExceeded { max_nodes: 2 })
    );

    assert_eq!(
        build_a11y_snapshot(
            &[NodeId(1)],
            &scene,
            &SnapshotLimits {
                max_depth: 2,
                ..SnapshotLimits::default()
            },
        ),
        Err(A11yError::DepthLimitExceeded {
            node: NodeId(3),
            max_depth: 2,
        })
    );

    assert_eq!(
        build_a11y_snapshot(
            &[NodeId(1)],
            &scene,
            &SnapshotLimits {
                max_text_bytes: 10,
                ..SnapshotLimits::default()
            },
        ),
        Err(A11yError::TextBudgetExceeded { max_text_bytes: 10 })
    );
}
