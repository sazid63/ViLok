#![forbid(unsafe_code)]

#[path = "../src/grid_layout_prototype.rs"]
mod grid_layout_prototype;

use grid_layout_prototype::{
    Axis, GridError, GridItem, GridSpec, MAX_EXTENT, MAX_GAP, MAX_ITEMS, MAX_TRACKS, Rect,
    TrackSpec, calculator_grid,
};

#[test]
fn solves_unequal_tracks_and_deterministic_rounding() {
    let rows = vec![
        TrackSpec::fixed(30),
        TrackSpec::flex(40, None, 1),
        TrackSpec::flex(40, Some(100), 2),
    ];
    let cols = vec![
        TrackSpec::flex(50, None, 1),
        TrackSpec::flex(50, None, 1),
        TrackSpec::flex(50, None, 1),
    ];
    let items = vec![
        GridItem {
            id: 1,
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 3,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 2,
            row: 1,
            col: 0,
            row_span: 2,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 3,
            row: 1,
            col: 1,
            row_span: 1,
            col_span: 2,
            min_width: 0,
            min_height: 0,
        },
    ];
    let grid = GridSpec::new(rows, cols, 10, 10, items).unwrap();

    // Usable width = 200 - 20 = 180; 180 - 150 = 30 leftover across 3 equal-weight cols => +10 each => [60, 60, 60].
    // With width = 202: usable = 182; 32 leftover => +11, +11, +10 (earlier tracks get remainder).
    let frame = grid.solve(202, 200).unwrap();
    assert_eq!(frame.col_widths, vec![61, 61, 60]);
    assert_eq!(frame.col_offsets, vec![0, 71, 142]);
    assert_eq!(frame.total_width, 202);

    // Rows: total_gap = 20, usable = 180. Min sum = 30 + 40 + 40 = 110. Leftover = 70.
    // Row 0 is fixed(30) weight 0. Row 1 (w=1) and Row 2 (w=2, max=100) share 70:
    // 70 * 1 / 3 = 23 rem 1, 70 * 2 / 3 = 46 rem 2 -> Row 2 gets remainder pixel (+47 -> 87), Row 1 gets +23 -> 63.
    assert_eq!(frame.row_heights, vec![30, 63, 87]);
    assert_eq!(frame.row_offsets, vec![0, 40, 113]);
    assert_eq!(frame.total_height, 200);

    // Span rects include internal gaps.
    assert_eq!(
        frame.items[0].rect,
        Rect {
            x: 0,
            y: 0,
            width: 202,
            height: 30,
        }
    );
    assert_eq!(
        frame.items[1].rect,
        Rect {
            x: 0,
            y: 40,
            width: 61,
            height: 160,
        }
    );
    assert_eq!(
        frame.items[2].rect,
        Rect {
            x: 71,
            y: 40,
            width: 131,
            height: 63,
        }
    );
}

#[test]
fn handles_capping_and_span_minimum_expansion() {
    let rows = vec![TrackSpec::flex(20, Some(50), 1)];
    let cols = vec![
        TrackSpec::flex(10, Some(30), 1),
        TrackSpec::flex(10, None, 1),
    ];
    let items = vec![GridItem {
        id: 1,
        row: 0,
        col: 0,
        row_span: 1,
        col_span: 2,
        min_width: 90,
        min_height: 0,
    }];
    let grid = GridSpec::new(rows, cols, 0, 10, items).unwrap();

    // Span min_width=90, gap=10 => tracks need 80 total.
    // Initial mins [10, 10] => deficit 60. Col 0 caps at 30 (+20), Col 1 takes remaining (+40 -> 50).
    // At available_width = 120: leftover = 120 - 10 - 80 = 30 goes entirely to uncapped Col 1 -> [30, 80].
    let frame = grid.solve(120, 100).unwrap();
    assert_eq!(frame.col_widths, vec![30, 80]);
    // Row 0 is capped at max=50, so total_height stays 50 <= 100.
    assert_eq!(frame.row_heights, vec![50]);
    assert_eq!(frame.total_height, 50);
}

#[test]
fn rejects_infeasible_constraints_and_invalid_specs() {
    let rows = vec![TrackSpec::flex(50, Some(60), 1)];
    let cols = vec![
        TrackSpec::flex(40, Some(50), 1),
        TrackSpec::flex(40, Some(50), 1),
    ];
    let grid = GridSpec::new(rows.clone(), cols.clone(), 0, 10, vec![]).unwrap();

    // Container too narrow for gaps + track mins (40 + 10 + 40 = 90).
    assert_eq!(
        grid.solve(89, 50).unwrap_err(),
        GridError::InfeasibleConstraints {
            axis: Axis::Column,
            required: 90,
            available: 89,
        }
    );
    // Container narrower than gaps alone.
    assert_eq!(
        grid.solve(5, 50).unwrap_err(),
        GridError::InfeasibleConstraints {
            axis: Axis::Column,
            required: 10,
            available: 5,
        }
    );

    // Single-track item minimum exceeds track max.
    let too_tall_item = vec![GridItem {
        id: 1,
        row: 0,
        col: 0,
        row_span: 1,
        col_span: 1,
        min_width: 0,
        min_height: 61,
    }];
    let g_tall = GridSpec::new(rows.clone(), cols.clone(), 0, 10, too_tall_item).unwrap();
    assert!(matches!(
        g_tall.solve(100, 100),
        Err(GridError::InfeasibleConstraints {
            axis: Axis::Row,
            ..
        })
    ));

    // Multi-track span minimum exceeds sum of track maxes + gap (50 + 10 + 50 = 110).
    let too_wide_span = vec![GridItem {
        id: 1,
        row: 0,
        col: 0,
        row_span: 1,
        col_span: 2,
        min_width: 111,
        min_height: 0,
    }];
    let g_wide = GridSpec::new(rows, cols, 0, 10, too_wide_span).unwrap();
    assert!(matches!(
        g_wide.solve(200, 100),
        Err(GridError::InfeasibleConstraints {
            axis: Axis::Column,
            ..
        })
    ));

    // Spec validation errors: empty, max < min, duplicate id, zero span, OOB, overlap, bounds.
    assert_eq!(
        GridSpec::new(vec![], vec![TrackSpec::fixed(10)], 0, 0, vec![]).unwrap_err(),
        GridError::EmptyTracks
    );
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::flex(20, Some(10), 1)],
            vec![TrackSpec::fixed(10)],
            0,
            0,
            vec![]
        )
        .unwrap_err(),
        GridError::InvalidTrackConstraint {
            axis: Axis::Row,
            index: 0,
        }
    );
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10)],
            MAX_GAP + 1,
            0,
            vec![]
        )
        .unwrap_err(),
        GridError::InvalidExtent
    );
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(1); MAX_TRACKS + 1],
            vec![TrackSpec::fixed(1)],
            0,
            0,
            vec![]
        )
        .unwrap_err(),
        GridError::TooManyTracks
    );

    let overlap_items = vec![
        GridItem {
            id: 1,
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 2,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 2,
            row: 0,
            col: 1,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
    ];
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10), TrackSpec::fixed(10)],
            0,
            0,
            overlap_items
        )
        .unwrap_err(),
        GridError::OverlappingItems {
            first_id: 1,
            second_id: 2,
        }
    );
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10)],
            0,
            0,
            vec![GridItem {
                id: 9,
                row: 0,
                col: 0,
                row_span: 0,
                col_span: 1,
                min_width: 0,
                min_height: 0,
            }]
        )
        .unwrap_err(),
        GridError::InvalidSpan { id: 9 }
    );
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10)],
            0,
            0,
            vec![GridItem {
                id: 9,
                row: 0,
                col: 1,
                row_span: 1,
                col_span: 1,
                min_width: 0,
                min_height: 0,
            }]
        )
        .unwrap_err(),
        GridError::ItemOutOfBounds { id: 9 }
    );
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10), TrackSpec::fixed(10)],
            0,
            0,
            vec![
                GridItem {
                    id: 7,
                    row: 0,
                    col: 0,
                    row_span: 1,
                    col_span: 1,
                    min_width: 0,
                    min_height: 0,
                },
                GridItem {
                    id: 7,
                    row: 0,
                    col: 1,
                    row_span: 1,
                    col_span: 1,
                    min_width: 0,
                    min_height: 0,
                },
            ]
        )
        .unwrap_err(),
        GridError::DuplicateItemId(7)
    );

    let many_items: Vec<GridItem> = (0..=MAX_ITEMS)
        .map(|i| GridItem {
            id: i as u32,
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        })
        .collect();
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10)],
            0,
            0,
            many_items
        )
        .unwrap_err(),
        GridError::TooManyItems
    );
}

#[test]
fn handles_tiny_large_sizes_and_overflow_guards() {
    let tiny = GridSpec::new(
        vec![TrackSpec::flex(1, None, 1)],
        vec![TrackSpec::flex(1, None, 1)],
        0,
        0,
        vec![GridItem {
            id: 1,
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
            min_width: 1,
            min_height: 1,
        }],
    )
    .unwrap();

    let f_tiny = tiny.solve(1, 1).unwrap();
    assert_eq!(
        f_tiny.items[0].rect,
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        }
    );

    let f_max = tiny.solve(MAX_EXTENT, MAX_EXTENT).unwrap();
    assert_eq!(
        f_max.items[0].rect,
        Rect {
            x: 0,
            y: 0,
            width: MAX_EXTENT,
            height: MAX_EXTENT,
        }
    );

    assert_eq!(tiny.solve(0, 10).unwrap_err(), GridError::InvalidExtent);
    assert_eq!(tiny.solve(10, 0).unwrap_err(), GridError::InvalidExtent);
    assert_eq!(
        tiny.solve(MAX_EXTENT + 1, 10).unwrap_err(),
        GridError::InvalidExtent
    );
    assert_eq!(
        tiny.solve(10, MAX_EXTENT + 1).unwrap_err(),
        GridError::InvalidExtent
    );

    // Overflow guard on row + row_span.
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(10)],
            vec![TrackSpec::fixed(10)],
            0,
            0,
            vec![GridItem {
                id: 1,
                row: usize::MAX,
                col: 0,
                row_span: 1,
                col_span: 1,
                min_width: 0,
                min_height: 0,
            }]
        )
        .unwrap_err(),
        GridError::Overflow
    );

    // Large track count sum exceeding MAX_EXTENT is rejected cleanly without overflow.
    assert_eq!(
        GridSpec::new(
            vec![TrackSpec::fixed(MAX_EXTENT + 1)],
            vec![TrackSpec::fixed(10)],
            0,
            0,
            vec![]
        )
        .unwrap_err(),
        GridError::InvalidExtent
    );
}

#[test]
fn calculator_grid_fixture_maintains_bounds_and_spans() {
    let calc = calculator_grid();
    assert_eq!(calc.rows().len(), 5);
    assert_eq!(calc.cols().len(), 4);
    assert_eq!(calc.items().len(), 15);

    // Minimum feasible size: cols = 56*3 + 64 + 3*8 = 256; rows = 64 + 4*44 + 4*8 = 272.
    assert!(matches!(
        calc.solve(255, 272),
        Err(GridError::InfeasibleConstraints {
            axis: Axis::Column,
            ..
        })
    ));
    assert!(matches!(
        calc.solve(256, 271),
        Err(GridError::InfeasibleConstraints {
            axis: Axis::Row,
            ..
        })
    ));

    for (w, h) in [(256, 272), (320, 360), (480, 600), (1024, 768)] {
        let frame = calc.solve(w, h).unwrap();
        assert!(frame.total_width <= w);
        assert!(frame.total_height <= h);
        assert_eq!(frame.items.len(), 15);

        for placed in &frame.items {
            assert!(placed.rect.width > 0);
            assert!(placed.rect.height > 0);
            assert!(placed.rect.x + placed.rect.width <= frame.total_width);
            assert!(placed.rect.y + placed.rect.height <= frame.total_height);
        }

        // Display (id 1) spans all 4 columns.
        let display = frame.items.iter().find(|i| i.id == 1).unwrap();
        assert_eq!(display.rect.x, 0);
        assert_eq!(display.rect.width, frame.total_width);

        // Equals button (id 13) spans rows 3..5 in column 3.
        let equals = frame.items.iter().find(|i| i.id == 13).unwrap();
        assert_eq!(equals.rect.x, frame.col_offsets[3]);
        assert_eq!(equals.rect.y, frame.row_offsets[3]);
        assert_eq!(
            equals.rect.height,
            frame.row_heights[3] + 8 + frame.row_heights[4]
        );

        // Zero button (id 14) spans columns 0..2 in row 4.
        let zero = frame.items.iter().find(|i| i.id == 14).unwrap();
        assert_eq!(zero.rect.x, 0);
        assert_eq!(zero.rect.y, frame.row_offsets[4]);
        assert_eq!(
            zero.rect.width,
            frame.col_widths[0] + 8 + frame.col_widths[1]
        );
    }
}
