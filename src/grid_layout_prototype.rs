#![forbid(unsafe_code)]
//! Proposal only: bounded two-dimensional grid-track layout solver for headless GUI scenes.
//! Isolated from existing `gui_layout_prototype` pane layout and `window_prototype` runtime.

pub const MAX_TRACKS: usize = 32;
pub const MAX_ITEMS: usize = 64;
pub const MAX_EXTENT: u32 = 65_536;
pub const MAX_GAP: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackSpec {
    pub min: u32,
    pub max: Option<u32>,
    pub weight: u32,
}

impl TrackSpec {
    pub const fn fixed(size: u32) -> Self {
        Self {
            min: size,
            max: Some(size),
            weight: 0,
        }
    }

    pub const fn flex(min: u32, max: Option<u32>, weight: u32) -> Self {
        Self { min, max, weight }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridItem {
    pub id: u32,
    pub row: usize,
    pub col: usize,
    pub row_span: usize,
    pub col_span: usize,
    pub min_width: u32,
    pub min_height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedItem {
    pub id: u32,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridFrame {
    pub items: Vec<PlacedItem>,
    pub col_offsets: Vec<u32>,
    pub col_widths: Vec<u32>,
    pub row_offsets: Vec<u32>,
    pub row_heights: Vec<u32>,
    pub total_width: u32,
    pub total_height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GridError {
    EmptyTracks,
    TooManyTracks,
    TooManyItems,
    DuplicateItemId(u32),
    InvalidExtent,
    InvalidTrackConstraint {
        axis: Axis,
        index: usize,
    },
    InvalidSpan {
        id: u32,
    },
    ItemOutOfBounds {
        id: u32,
    },
    OverlappingItems {
        first_id: u32,
        second_id: u32,
    },
    InfeasibleConstraints {
        axis: Axis,
        required: u32,
        available: u32,
    },
    Overflow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridSpec {
    rows: Vec<TrackSpec>,
    cols: Vec<TrackSpec>,
    row_gap: u32,
    col_gap: u32,
    items: Vec<GridItem>,
}

impl GridSpec {
    pub fn new(
        rows: Vec<TrackSpec>,
        cols: Vec<TrackSpec>,
        row_gap: u32,
        col_gap: u32,
        items: Vec<GridItem>,
    ) -> Result<Self, GridError> {
        if rows.is_empty() || cols.is_empty() {
            return Err(GridError::EmptyTracks);
        }
        if rows.len() > MAX_TRACKS || cols.len() > MAX_TRACKS {
            return Err(GridError::TooManyTracks);
        }
        if items.len() > MAX_ITEMS {
            return Err(GridError::TooManyItems);
        }
        if row_gap > MAX_GAP || col_gap > MAX_GAP {
            return Err(GridError::InvalidExtent);
        }

        validate_tracks(&rows, Axis::Row)?;
        validate_tracks(&cols, Axis::Column)?;

        let mut occupancy = vec![None::<u32>; rows.len() * cols.len()];
        for (idx, item) in items.iter().enumerate() {
            if items[..idx].iter().any(|prev| prev.id == item.id) {
                return Err(GridError::DuplicateItemId(item.id));
            }
            if item.row_span == 0 || item.col_span == 0 {
                return Err(GridError::InvalidSpan { id: item.id });
            }
            let row_end = item
                .row
                .checked_add(item.row_span)
                .ok_or(GridError::Overflow)?;
            let col_end = item
                .col
                .checked_add(item.col_span)
                .ok_or(GridError::Overflow)?;
            if row_end > rows.len() || col_end > cols.len() {
                return Err(GridError::ItemOutOfBounds { id: item.id });
            }
            if item.min_width > MAX_EXTENT || item.min_height > MAX_EXTENT {
                return Err(GridError::InvalidExtent);
            }

            for r in item.row..row_end {
                for c in item.col..col_end {
                    let cell_idx = r * cols.len() + c;
                    if let Some(existing_id) = occupancy[cell_idx] {
                        return Err(GridError::OverlappingItems {
                            first_id: existing_id,
                            second_id: item.id,
                        });
                    }
                    occupancy[cell_idx] = Some(item.id);
                }
            }
        }

        Ok(Self {
            rows,
            cols,
            row_gap,
            col_gap,
            items,
        })
    }

    pub fn rows(&self) -> &[TrackSpec] {
        &self.rows
    }

    pub fn cols(&self) -> &[TrackSpec] {
        &self.cols
    }

    pub fn items(&self) -> &[GridItem] {
        &self.items
    }

    pub fn solve(
        &self,
        available_width: u32,
        available_height: u32,
    ) -> Result<GridFrame, GridError> {
        if available_width == 0
            || available_height == 0
            || available_width > MAX_EXTENT
            || available_height > MAX_EXTENT
        {
            return Err(GridError::InvalidExtent);
        }

        let col_spans: Vec<(usize, usize, u32)> = self
            .items
            .iter()
            .map(|item| (item.col, item.col_span, item.min_width))
            .collect();
        let row_spans: Vec<(usize, usize, u32)> = self
            .items
            .iter()
            .map(|item| (item.row, item.row_span, item.min_height))
            .collect();

        let (col_widths, col_offsets, total_width) = solve_axis(
            &self.cols,
            self.col_gap,
            available_width,
            &col_spans,
            Axis::Column,
        )?;
        let (row_heights, row_offsets, total_height) = solve_axis(
            &self.rows,
            self.row_gap,
            available_height,
            &row_spans,
            Axis::Row,
        )?;

        let mut placed = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let x = col_offsets[item.col];
            let y = row_offsets[item.row];
            let width = span_extent(&col_widths, item.col, item.col_span, self.col_gap)?;
            let height = span_extent(&row_heights, item.row, item.row_span, self.row_gap)?;
            placed.push(PlacedItem {
                id: item.id,
                rect: Rect {
                    x,
                    y,
                    width,
                    height,
                },
            });
        }

        Ok(GridFrame {
            items: placed,
            col_offsets,
            col_widths,
            row_offsets,
            row_heights,
            total_width,
            total_height,
        })
    }
}

fn validate_tracks(tracks: &[TrackSpec], axis: Axis) -> Result<(), GridError> {
    for (index, track) in tracks.iter().enumerate() {
        if track.min > MAX_EXTENT {
            return Err(GridError::InvalidExtent);
        }
        if let Some(max) = track.max {
            if max > MAX_EXTENT {
                return Err(GridError::InvalidExtent);
            }
            if max < track.min {
                return Err(GridError::InvalidTrackConstraint { axis, index });
            }
        }
    }
    Ok(())
}

fn span_extent(sizes: &[u32], start: usize, span: usize, gap: u32) -> Result<u32, GridError> {
    let end = start.checked_add(span).ok_or(GridError::Overflow)?;
    let gap_count = u32::try_from(span.saturating_sub(1)).map_err(|_| GridError::Overflow)?;
    let gaps = gap_count.checked_mul(gap).ok_or(GridError::Overflow)?;
    let mut sum = gaps;
    for &size in &sizes[start..end] {
        sum = sum.checked_add(size).ok_or(GridError::Overflow)?;
    }
    Ok(sum)
}

fn solve_axis(
    tracks: &[TrackSpec],
    gap: u32,
    available: u32,
    item_spans: &[(usize, usize, u32)],
    axis: Axis,
) -> Result<(Vec<u32>, Vec<u32>, u32), GridError> {
    let gap_count =
        u32::try_from(tracks.len().saturating_sub(1)).map_err(|_| GridError::Overflow)?;
    let total_gap = gap_count.checked_mul(gap).ok_or(GridError::Overflow)?;
    if total_gap > available {
        return Err(GridError::InfeasibleConstraints {
            axis,
            required: total_gap,
            available,
        });
    }
    let usable = available - total_gap;

    let mut sizes: Vec<u32> = tracks.iter().map(|t| t.min).collect();

    // 1. Apply single-track item minimums first.
    for &(start, span, min_size) in item_spans {
        if span == 1 && min_size > sizes[start] {
            if let Some(max) = tracks[start].max
                && min_size > max
            {
                let required = total_gap.checked_add(min_size).ok_or(GridError::Overflow)?;
                return Err(GridError::InfeasibleConstraints {
                    axis,
                    required,
                    available,
                });
            }
            sizes[start] = min_size;
        }
    }

    // 2. Apply multi-track span minimums deterministically.
    for &(start, span, min_size) in item_spans {
        if span <= 1 || min_size == 0 {
            continue;
        }
        let end = start + span;
        let current = span_extent(&sizes, start, span, gap)?;
        if current < min_size {
            let mut deficit = min_size - current;
            let unallocated = distribute_into_range(&mut sizes, tracks, start..end, deficit, true)?;
            deficit = unallocated;
            if deficit > 0 {
                // Fall back to unweighted distribution across any tracks with remaining headroom.
                let remaining =
                    distribute_into_range(&mut sizes, tracks, start..end, deficit, false)?;
                if remaining > 0 {
                    let required = total_gap.checked_add(min_size).ok_or(GridError::Overflow)?;
                    return Err(GridError::InfeasibleConstraints {
                        axis,
                        required,
                        available,
                    });
                }
            }
        }
    }

    let min_sum = checked_sum(&sizes)?;
    if min_sum > usable {
        let required = min_sum.checked_add(total_gap).ok_or(GridError::Overflow)?;
        return Err(GridError::InfeasibleConstraints {
            axis,
            required,
            available,
        });
    }

    // 3. Distribute leftover space stably across flexible tracks.
    let leftover = usable - min_sum;
    if leftover > 0 {
        let _ = distribute_into_range(&mut sizes, tracks, 0..tracks.len(), leftover, true)?;
    }

    let mut offsets = Vec::with_capacity(tracks.len());
    let mut cursor = 0u32;
    for (i, &size) in sizes.iter().enumerate() {
        offsets.push(cursor);
        cursor = cursor.checked_add(size).ok_or(GridError::Overflow)?;
        if i + 1 < tracks.len() {
            cursor = cursor.checked_add(gap).ok_or(GridError::Overflow)?;
        }
    }

    Ok((sizes, offsets, cursor))
}

fn checked_sum(values: &[u32]) -> Result<u32, GridError> {
    let mut sum = 0u32;
    for &v in values {
        sum = sum.checked_add(v).ok_or(GridError::Overflow)?;
    }
    Ok(sum)
}

/// Distributes `amount` across `range` up to each track's `max`, using largest-remainder
/// rounding with deterministic earlier-index tie breaking. Returns any unallocated remainder.
fn distribute_into_range(
    sizes: &mut [u32],
    tracks: &[TrackSpec],
    range: std::ops::Range<usize>,
    mut amount: u32,
    weighted: bool,
) -> Result<u32, GridError> {
    while amount > 0 {
        let mut active: Vec<(usize, u32, u32)> = Vec::new();
        let mut total_weight = 0u64;

        for idx in range.clone() {
            let headroom = match tracks[idx].max {
                Some(max) => max.saturating_sub(sizes[idx]),
                None => amount,
            };
            if headroom == 0 {
                continue;
            }
            let w = if weighted { tracks[idx].weight } else { 1 };
            if w == 0 {
                continue;
            }
            total_weight = total_weight
                .checked_add(u64::from(w))
                .ok_or(GridError::Overflow)?;
            active.push((idx, w, headroom));
        }

        if active.is_empty() || total_weight == 0 {
            break;
        }

        let mut shares: Vec<(usize, u32, u64, u32)> = Vec::with_capacity(active.len());
        let mut base_sum = 0u32;
        for (idx, w, headroom) in active {
            let exact_num = u64::from(amount) * u64::from(w);
            let base = u32::try_from(exact_num / total_weight).map_err(|_| GridError::Overflow)?;
            let rem = exact_num % total_weight;
            base_sum = base_sum.checked_add(base).ok_or(GridError::Overflow)?;
            shares.push((idx, base, rem, headroom));
        }

        let rem_pixels = amount - base_sum;
        if rem_pixels > 0 {
            // Deterministic order: larger fractional remainder first, then earlier track index.
            let mut order: Vec<usize> = (0..shares.len()).collect();
            order.sort_by(|&a, &b| {
                shares[b]
                    .2
                    .cmp(&shares[a].2)
                    .then_with(|| shares[a].0.cmp(&shares[b].0))
            });
            for &pos in order.iter().take(rem_pixels as usize) {
                shares[pos].1 = shares[pos].1.checked_add(1).ok_or(GridError::Overflow)?;
            }
        }

        let mut allocated = 0u32;
        for (idx, want, _, headroom) in shares {
            let give = want.min(headroom);
            sizes[idx] = sizes[idx].checked_add(give).ok_or(GridError::Overflow)?;
            allocated = allocated.checked_add(give).ok_or(GridError::Overflow)?;
        }

        if allocated == 0 {
            break;
        }
        amount -= allocated;
    }

    Ok(amount)
}

/// Headless calculator-like grid fixture with unequal row/column tracks,
/// a 4-column display span, a 2-column zero key, and a 2-row equals key.
pub fn calculator_grid() -> GridSpec {
    let rows = vec![
        TrackSpec::flex(64, Some(112), 2), // Display row (taller)
        TrackSpec::flex(44, Some(80), 1),
        TrackSpec::flex(44, Some(80), 1),
        TrackSpec::flex(44, Some(80), 1),
        TrackSpec::flex(44, Some(80), 1),
    ];
    let cols = vec![
        TrackSpec::flex(56, None, 1),
        TrackSpec::flex(56, None, 1),
        TrackSpec::flex(56, None, 1),
        TrackSpec::flex(64, Some(120), 2), // Operator column (wider min, higher weight)
    ];

    let items = vec![
        // Display spanning all 4 columns
        GridItem {
            id: 1,
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 4,
            min_width: 200,
            min_height: 64,
        },
        // Row 1: 7, 8, 9, /
        GridItem {
            id: 2,
            row: 1,
            col: 0,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 3,
            row: 1,
            col: 1,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 4,
            row: 1,
            col: 2,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 5,
            row: 1,
            col: 3,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        // Row 2: 4, 5, 6, *
        GridItem {
            id: 6,
            row: 2,
            col: 0,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 7,
            row: 2,
            col: 1,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 8,
            row: 2,
            col: 2,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 9,
            row: 2,
            col: 3,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        // Row 3: 1, 2, 3, = (spanning 2 rows)
        GridItem {
            id: 10,
            row: 3,
            col: 0,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 11,
            row: 3,
            col: 1,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 12,
            row: 3,
            col: 2,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
        GridItem {
            id: 13,
            row: 3,
            col: 3,
            row_span: 2,
            col_span: 1,
            min_width: 0,
            min_height: 80,
        },
        // Row 4: 0 (spanning 2 cols), .
        GridItem {
            id: 14,
            row: 4,
            col: 0,
            row_span: 1,
            col_span: 2,
            min_width: 112,
            min_height: 0,
        },
        GridItem {
            id: 15,
            row: 4,
            col: 2,
            row_span: 1,
            col_span: 1,
            min_width: 0,
            min_height: 0,
        },
    ];

    GridSpec::new(rows, cols, 8, 8, items).expect("valid built-in calculator grid")
}
