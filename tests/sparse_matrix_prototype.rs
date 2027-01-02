#![forbid(unsafe_code)]

#[path = "../src/sparse_matrix_prototype.rs"]
mod sparse_matrix_prototype;

use sparse_matrix_prototype::{SparseLimits, SparseMatrix};
use vilok::{
    decimal::Decimal,
    matrix_prototype::{Matrix, MatrixLimits},
};

fn d(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}

#[test]
fn rectangular_round_trip_and_zero_elision() {
    let limits = SparseLimits::default();
    let (sparse, work) = SparseMatrix::from_entries(
        2,
        4,
        &[(2, 3, d("-1.25")), (1, 2, d("0.00")), (1, 4, d("7.5"))],
        limits,
    )
    .unwrap();
    assert!(work > 0);
    assert_eq!(sparse.rows(), 2);
    assert_eq!(sparse.columns(), 4);
    assert_eq!(sparse.nonzero_count(), 2);
    assert_eq!(sparse.get(1, 2).unwrap(), Decimal::ZERO);
    assert_eq!(sparse.get(1, 4).unwrap(), d("7.5"));
    assert_eq!(sparse.get(2, 3).unwrap(), d("-1.25"));
    assert_eq!(sparse.entries(), vec![(1, 4, d("7.5")), (2, 3, d("-1.25"))]);

    let (dense, _) = sparse.to_dense(limits).unwrap();
    let (back, _) = SparseMatrix::from_dense(&dense, limits).unwrap();
    assert_eq!(back, sparse);
}

#[test]
fn empty_nonzero_set_round_trips() {
    let limits = SparseLimits::default();
    let (empty, _) = SparseMatrix::empty(3, 2, limits).unwrap();
    assert_eq!(empty.nonzero_count(), 0);
    assert_eq!(empty.get(3, 2).unwrap(), Decimal::ZERO);

    let (dense, _) = empty.to_dense(limits).unwrap();
    assert_eq!(
        dense,
        Matrix::filled(3, 2, Decimal::ZERO, limits.dense).unwrap()
    );
    let (back, _) = SparseMatrix::from_dense(&dense, limits).unwrap();
    assert_eq!(back, empty);
}

#[test]
fn rejects_invalid_shapes_coordinates_and_duplicates() {
    let limits = SparseLimits::default();
    assert!(SparseMatrix::empty(0, 3, limits).is_err());
    assert!(SparseMatrix::empty(3, 0, limits).is_err());
    assert!(SparseMatrix::from_entries(2, 2, &[(0, 1, d("1"))], limits).is_err());
    assert!(SparseMatrix::from_entries(2, 2, &[(3, 1, d("1"))], limits).is_err());
    assert!(SparseMatrix::from_entries(2, 2, &[(1, 3, d("1"))], limits).is_err());
    assert!(SparseMatrix::from_entries(2, 2, &[(1, 1, d("0")), (1, 1, d("2"))], limits).is_err());

    let (m, _) = SparseMatrix::empty(2, 2, limits).unwrap();
    assert!(m.get(0, 1).is_err());
    assert!(m.get(1, 3).is_err());
}

#[test]
fn enforces_sparse_and_dense_materialization_limits() {
    let limits = SparseLimits {
        max_nonzeros: 1,
        ..SparseLimits::default()
    };
    assert!(SparseMatrix::from_entries(2, 2, &[(1, 1, d("1")), (2, 2, d("2"))], limits).is_err());

    // Large sparse matrix is valid, but dense materialization is refused before allocation.
    let big_limits = SparseLimits {
        dense: MatrixLimits {
            max_rows: 10,
            max_columns: 10,
            max_elements: 50,
        },
        ..SparseLimits::default()
    };
    let (big, _) = SparseMatrix::from_entries(100, 100, &[(50, 50, d("1"))], big_limits).unwrap();
    assert!(big.to_dense(big_limits).is_err());

    let tight_work = SparseLimits {
        max_work: 5,
        ..SparseLimits::default()
    };
    let (small, _) = SparseMatrix::empty(3, 3, tight_work).unwrap();
    assert!(small.to_dense(tight_work).is_err());
}
