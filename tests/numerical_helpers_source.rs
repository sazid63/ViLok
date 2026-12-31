#![forbid(unsafe_code)]
//! Source-level coverage for the opt-in exact numerical library slice.
use std::process::Command;

const EXAMPLE: &str = include_str!("../examples/candidates/numerical-engineering.vilok");
const EXPECTED: &[u8] = b"45\n12\n4\n25\n";

fn run(source: &str) -> vilok::web::play::PlayResult {
    vilok::web::play::run(source, "", 4096)
}

#[test]
fn candidate_example_runs_through_cli_and_playground() {
    let native = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .args(["run", "examples/candidates/numerical-engineering.vilok"])
        .output()
        .unwrap();
    let web = run(EXAMPLE);
    if cfg!(feature = "candidate-numerical-helpers") {
        assert!(
            native.status.success(),
            "{}",
            String::from_utf8_lossy(&native.stderr)
        );
        assert!(web.ok, "{}", web.message);
        assert_eq!(native.stdout, EXPECTED);
        assert_eq!(web.output, EXPECTED);
    } else {
        assert!(!native.status.success());
        assert!(native.stdout.is_empty());
        assert!(!web.ok);
        assert!(web.output.is_empty());
    }
}

#[test]
#[cfg(feature = "candidate-numerical-helpers")]
fn exact_rounding_and_boundaries_are_explicit() {
    let source = r#"show library numerics.interpolate using 0, 0, 2, 1, 1, 0
show library numerics.interpolate using 0, 0, -2, -1, -1, 0
set values to library numerics.sequence using 7, -2, 0
show length of values"#;
    let result = run(source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"1\n-1\n0\n");
}

#[test]
#[cfg(feature = "candidate-numerical-helpers")]
fn data_errors_and_overflow_are_catchable() {
    let source = r#"set empty to an empty list of numbers
try
    set result to library numerics.polynomial using empty, 3
otherwise
    show "empty polynomial"
end try
try
    set result to library numerics.interpolate using 2, 3, 2, 8, 4, 2
otherwise
    show "same endpoint"
end try
try
    set result to library numerics.interpolate using 0, 0, 2, 1, 1, 11
otherwise
    show "precision limit"
end try
try
    set result to library numerics.trapezoidal_integral using empty, 1
otherwise
    show "too few samples"
end try
set coefficients to list of 9223372036854775807, 0
try
    set result to library numerics.polynomial using coefficients, 100
otherwise
    show "number overflow"
end try
set maximum to 9223372036854775807
try
    set result to library numerics.sequence using maximum, 1, 2
otherwise
    show "sequence overflow"
end try"#;
    let result = run(source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(
        result.output,
        b"empty polynomial\nsame endpoint\nprecision limit\ntoo few samples\nnumber overflow\nsequence overflow\n"
    );
}

#[test]
#[cfg(feature = "candidate-numerical-helpers")]
fn malformed_calls_fail_check_before_running_steps() {
    for source in [
        "show \"before\"\nset result to library numerics.sequence using 1, 2",
        "show \"before\"\nset result to library numerics.polynomial using 1, 2",
        "show \"before\"\nset values to list of \"wrong\"\nset result to library numerics.polynomial using values, 2",
    ] {
        let result = run(source);
        assert!(!result.ok, "{source}");
        assert!(result.output.is_empty(), "{source}");
    }
}

#[test]
#[cfg(feature = "candidate-numerical-helpers")]
fn list_limits_are_catchable_data_errors() {
    let coefficients = vec!["1"; 257].join(", ");
    let samples = vec!["1"; 513].join(", ");
    let source = format!(
        r#"set coefficients to list of {coefficients}
try
    set result to library numerics.polynomial using coefficients, 1
otherwise
    show "coefficient limit"
end try
set samples to list of {samples}
try
    set result to library numerics.trapezoidal_integral using samples, 1
otherwise
    show "sample limit"
end try
try
    set result to library numerics.sequence using 1, 1, 257
otherwise
    show "sequence limit"
end try"#
    );
    let result = run(&source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(
        result.output,
        b"coefficient limit\nsample limit\nsequence limit\n"
    );
}

#[test]
#[cfg(feature = "candidate-numerical-helpers")]
fn trapezoidal_integral_zero_and_negative_spacing_are_well_defined() {
    // samples = [1, 2, 3, 4]: total = 0.5*1 + 2 + 3 + 0.5*4 = 7.5.
    // spacing = 0 always yields exactly 0, whatever the samples.
    // spacing = -1 yields the exact negation of the spacing = 1 result.
    let source = r#"set samples to list of 1, 2, 3, 4
show library numerics.trapezoidal_integral using samples, 1
show library numerics.trapezoidal_integral using samples, 0
show library numerics.trapezoidal_integral using samples, -1"#;
    let result = run(source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"7.5\n0\n-7.5\n");
}

#[test]
#[cfg(feature = "candidate-numerical-helpers")]
fn cumulative_work_exhausts_across_repeated_calls_without_a_partial_result() {
    // Each numerics.sequence call below charges 256 list steps; 5,000 calls
    // charge 1,280,000, comfortably over the shared run's 1,000,000-step
    // budget, so the cumulative charge across repeated calls -- not any
    // single call -- is what must exhaust it. The final "show total" line
    // must never run: the run should refuse before publishing any output,
    // rather than printing a partial total.
    let source = r#"set total to 0
repeat 5000 times
    set values to library numerics.sequence using 1, 1, 256
    set total to total + length of values
end repeat
show total"#;
    let result = run(source);
    assert!(!result.ok);
    assert!(
        result.message.contains("list steps"),
        "expected the run's list-step budget-exhaustion diagnostic, got: {}",
        result.message
    );
    assert!(
        result.output.is_empty(),
        "expected no output once the budget was exhausted partway through the repeated calls, got: {:?}",
        String::from_utf8_lossy(&result.output)
    );
}
