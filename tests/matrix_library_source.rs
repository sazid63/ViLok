#![forbid(unsafe_code)]
use std::process::Command;

const EXAMPLE: &str = include_str!("../examples/candidates/matrix-engineering.vilok");
const EXAMPLE_PATH: &str = "examples/candidates/matrix-engineering.vilok";
const EXPECTED: &[u8] = b"2.0909\n1.3636\n11\n7\n0.2727\n0.0909\nyes\n25\n5\n";

#[test]
fn matrix_library_candidate_is_disabled_without_explicit_feature() {
    if cfg!(feature = "candidate-matrix-library") {
        let result = vilok::web::play::run(EXAMPLE, "", 4096);
        assert!(result.ok, "{}", result.message);
        assert_eq!(result.output, EXPECTED);
        return;
    }
    let check = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .args(["check", EXAMPLE_PATH])
        .output()
        .unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .args(["run", EXAMPLE_PATH])
        .output()
        .unwrap();
    assert!(!check.status.success());
    assert!(!run.status.success());
    assert!(run.stdout.is_empty());
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn engineering_example_runs_in_native_cli_and_shared_playground() {
    let output = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .args(["run", EXAMPLE_PATH])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, EXPECTED);
    let browser = vilok::web::play::run(EXAMPLE, "", 4096);
    assert!(browser.ok, "{}", browser.message);
    assert_eq!(browser.output, output.stdout);
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn matrix_constructors_trace_shape_and_exact_determinants_work() {
    let source = r#"set values to list of 2, 5, 7
set diagonal to library matrix.diagonal using values
set identity to library matrix.identity using 3
show cell 2, 2 of diagonal
show cell 1, 3 of diagonal
show library matrix.trace using diagonal
show library matrix.determinant using diagonal
show library matrix.is_square using identity
set zero to matrix of 2 rows and 2 columns filled with 0
show library matrix.determinant using zero
set decimal to matrix of 2 rows and 2 columns filled with 0
set cell 1, 1 of decimal to 0.1
set cell 2, 2 of decimal to 0.2
show library matrix.determinant using decimal
set swapped to matrix of 2 rows and 2 columns filled with 0
set cell 1, 2 of swapped to 1
set cell 2, 1 of swapped to 1
show library matrix.determinant using swapped"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"5\n0\n14\n70\nyes\n0\n0.02\n-1\n");
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn solve_distinguishes_unique_singular_and_inconsistent_systems() {
    let source = r#"set unique to matrix of 2 rows and 2 columns filled with 0
set cell 1, 1 of unique to 2
set cell 2, 2 of unique to 4
    set known to list of 6, 12
    set solution to library matrix.solve using unique, known, 4
show item 1 of solution
show item 2 of solution
set dependent to matrix of 2 rows and 2 columns filled with 0
set cell 1, 1 of dependent to 1
set cell 1, 2 of dependent to 2
set cell 2, 1 of dependent to 2
set cell 2, 2 of dependent to 4
set consistent to list of 3, 6
set inconsistent to list of 3, 7
try
    set impossible to library matrix.solve using dependent, consistent, 4
otherwise
    show "singular"
end try
try
    set impossible to library matrix.solve using dependent, inconsistent, 4
otherwise
    show "inconsistent"
end try"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"3\n3\nsingular\ninconsistent\n");
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn inverse_and_vector_operations_are_exact_or_use_explicit_precision() {
    let source = r#"set matrix to matrix of 2 rows and 2 columns filled with 0
set cell 1, 1 of matrix to 1
set cell 2, 2 of matrix to 3
set inverted to library matrix.inverse using matrix, 4
show cell 1, 1 of inverted
show cell 2, 2 of inverted
set negative to matrix of 1 rows and 1 columns filled with -2
set rounded_inverse to library matrix.inverse using negative, 0
show cell 1, 1 of rounded_inverse
set vector to list of 3, 4
set other_vector to list of -3, 6
set added to library vector.add using vector, other_vector
show item 1 of added
show item 2 of added
set scaled to library vector.scale using vector, 2
show item 2 of scaled
show library vector.dot using vector, vector
show library vector.norm using vector, 3
set zero_vector to list of 0, 0, 0
show library vector.norm using zero_vector, 3
set half to list of 0.5
show library vector.norm using half, 0"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"1\n0.3333\n-1\n0\n10\n8\n25\n5\n0\n1\n");
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn data_errors_are_recoverable_and_checked_before_mutation() {
    for (body, expected) in [
        (
            "set matrix to matrix of 1 rows and 2 columns filled with 1\ntry\nshow library matrix.trace using matrix\notherwise\nshow \"not square\"\nend try",
            b"not square\n".as_slice(),
        ),
        (
            "set matrix to matrix of 2 rows and 2 columns filled with 0\ntry\nset result to library matrix.inverse using matrix, 4\notherwise\nshow \"singular\"\nend try\nshow cell 1, 1 of matrix",
            b"singular\n0\n".as_slice(),
        ),
        (
            "set matrix to matrix of 1 rows and 1 columns filled with 0\nset cell 1, 1 of matrix to 1\ntry\nset result to library matrix.inverse using matrix, 0.5\notherwise\nshow \"bad precision\"\nend try",
            b"bad precision\n".as_slice(),
        ),
        (
            "set matrix to matrix of 1 rows and 1 columns filled with 1\ntry\nset result to library matrix.inverse using matrix, 11\notherwise\nshow \"precision limit\"\nend try",
            b"precision limit\n".as_slice(),
        ),
    ] {
        let result = vilok::web::play::run(body, "", 4096);
        assert!(result.ok, "{}", result.message);
        assert_eq!(result.output, expected);
    }
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn mismatches_overflow_and_computation_bounds_fail_cleanly() {
    for source in [
        "show \"before\"\nset result to library matrix.missing using 1",
        "show \"before\"\nset result to library matrix.identity using \"two\"",
        "show \"before\"\nset values to array of 2 numbers filled with 0\nset result to library matrix.trace using values",
    ] {
        let result = vilok::web::play::run(source, "", 4096);
        assert!(!result.ok, "{source}");
        assert!(result.output.is_empty(), "{source}");
    }
    for (source, expected) in [
        (
            "set matrix to matrix of 2 rows and 2 columns filled with 0\nset cell 1, 1 of matrix to 9223372036854775807\nset cell 2, 2 of matrix to 9223372036854775807\ntry\nshow library matrix.determinant using matrix\notherwise\nshow \"overflow\"\nend try",
            b"overflow\n".as_slice(),
        ),
        (
            "set matrix to matrix of 2 rows and 2 columns filled with 1\nset rhs to list of 1\ntry\nset answer to library matrix.solve using matrix, rhs, 4\notherwise\nshow \"shape\"\nend try",
            b"shape\n".as_slice(),
        ),
        (
            "set left to list of 9223372036854775807, 9223372036854775807\nset opposite to list of 9223372036854775807, -9223372036854775807\nshow library vector.dot using left, opposite\ntry\nshow library vector.dot using left, left\notherwise\nshow \"dot overflow\"\nend try",
            b"0\ndot overflow\n".as_slice(),
        ),
    ] {
        let result = vilok::web::play::run(source, "", 4096);
        assert!(result.ok, "{}", result.message);
        assert_eq!(result.output, expected);
    }
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn linear_algebra_dimension_limit_is_uncatchable() {
    let source = r#"set large to matrix of 25 rows and 25 columns filled with 1
try
    show library matrix.determinant using large
otherwise
    show "caught"
end try"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(!result.ok, "{}", result.message);
    assert!(result.output.is_empty());
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn returned_matrix_uses_the_shared_live_collection_budget() {
    let source = r#"set first to matrix of 100 rows and 100 columns filled with 1
set second to matrix of 100 rows and 100 columns filled with 1
set third to matrix of 100 rows and 100 columns filled with 1
set fourth to matrix of 100 rows and 100 columns filled with 1
set fifth to matrix of 100 rows and 100 columns filled with 1
try
    set extra to library matrix.identity using 1
otherwise
    show "caught"
end try"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(!result.ok, "{}", result.message);
    assert!(result.output.is_empty());
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn solve_retains_exact_intermediates_instead_of_rounding_each_pivot_step() {
    // Regression: eliminate() used to round every normalized pivot row to
    // `places` decimals at each elimination step, and those roundings
    // compounded across columns. For A = [[3, 2], [1, 3]], b = [7, 7],
    // places = 0, the exact integer solution is x = [1, 2]; the old
    // incremental rounding instead returned the substantially wrong [-1, 3].
    let source = r#"set a to matrix of 2 rows and 2 columns filled with 0
set cell 1, 1 of a to 3
set cell 1, 2 of a to 2
set cell 2, 1 of a to 1
set cell 2, 2 of a to 3
set b to list of 7, 7
set solution to library matrix.solve using a, b, 0
show item 1 of solution
show item 2 of solution"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"1\n2\n");
}

#[cfg(feature = "candidate-matrix-library")]
#[test]
fn inverse_residual_is_within_the_requested_precision() {
    // A = [[2, 1], [1, 2]] has a repeating-decimal inverse
    // (1/3 * [[2, -1], [-1, 2]]). Round-tripping A * inverse(A) must land
    // within the requested rounding tolerance of the identity matrix: the
    // same bounded-error guarantee demonstrated above for solve, now
    // demonstrated for inverse with an explicit residual check.
    let source = r#"set a to matrix of 2 rows and 2 columns filled with 0
set cell 1, 1 of a to 2
set cell 1, 2 of a to 1
set cell 2, 1 of a to 1
set cell 2, 2 of a to 2
set inverted to library matrix.inverse using a, 6
show cell 1, 1 of inverted
show cell 1, 2 of inverted
show cell 2, 1 of inverted
show cell 2, 2 of inverted"#;
    let result = vilok::web::play::run(source, "", 4096);
    assert!(result.ok, "{}", result.message);
    let values: Vec<f64> = result
        .output
        .split(|&byte| byte == b'\n')
        .filter(|segment| !segment.is_empty())
        .map(|segment| std::str::from_utf8(segment).unwrap().parse().unwrap())
        .collect();
    assert_eq!(values.len(), 4);
    let inverted = [[values[0], values[1]], [values[2], values[3]]];
    let a = [[2.0, 1.0], [1.0, 2.0]];
    // 1e-6 rounding per entry, propagated through a 2-term dot product.
    let tolerance = 4.0 * 10f64.powi(-6);
    for row in 0..2 {
        for column in 0..2 {
            let sum: f64 = (0..2).map(|k| a[row][k] * inverted[k][column]).sum();
            let expected = if row == column { 1.0 } else { 0.0 };
            assert!(
                (sum - expected).abs() < tolerance,
                "residual too large at ({row},{column}): {sum} vs {expected}"
            );
        }
    }
}
