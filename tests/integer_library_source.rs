#![forbid(unsafe_code)]
//! Source-level tests for the opt-in integer library calls.
use std::process::Command;

const EXAMPLE: &str = include_str!("../examples/candidates/integer-scheduling.vilok");
const EXPECTED: &[u8] = b"42\n252\nyes\n-1\nyes\nno\nyes\n120\n";

fn run(source: &str) -> vilok::web::play::PlayResult {
    vilok::web::play::run(source, "", 4096)
}

#[test]
fn candidate_example_runs_natively_and_in_the_playground_or_is_opt_in() {
    let native = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .args(["run", "examples/candidates/integer-scheduling.vilok"])
        .output()
        .unwrap();
    let web = run(EXAMPLE);
    if cfg!(feature = "candidate-integer-helpers") {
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
#[cfg(feature = "candidate-integer-helpers")]
fn whole_number_helpers_cover_zero_negatives_and_number_edges() {
    let source = r#"show library integer.gcd using 0, 0
show library integer.gcd using -84, 30
show library integer.gcd using -9223372036854775808, 2
    show library integer.lcm using 0, -9
show library integer.lcm using -4, 6
show library integer.is_divisible using -18, 6
show library integer.is_divisible using 19, 6
show library integer.sign using 0
show library integer.sign using 9223372036854775807
show library integer.is_even using -4
show library integer.is_odd using -5"#;
    let result = run(source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"0\n6\n2\n0\n12\nyes\nno\n0\n1\nyes\nyes\n");
}

#[test]
#[cfg(feature = "candidate-integer-helpers")]
fn invalid_whole_values_divisors_and_unrepresentable_results_are_catchable() {
    let source = r#"try
    set result to library integer.gcd using 5.5, 10
otherwise
    show "fraction rejected"
end try
try
    set result to library integer.is_prime using 2.5
otherwise
    show "fraction rejected"
end try
try
    set result to library integer.is_divisible using 10, 0
otherwise
    show "zero divisor"
end try
try
    set result to library integer.lcm using -9223372036854775808, 1
otherwise
    show "result outside Number"
end try
try
    set result to library integer.gcd using -9223372036854775808, 0
otherwise
    show "gcd outside Number"
end try"#;
    let result = run(source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(
        result.output,
        b"fraction rejected\nfraction rejected\nzero divisor\nresult outside Number\ngcd outside Number\n"
    );
}

#[test]
#[cfg(feature = "candidate-integer-helpers")]
fn wrong_kinds_and_arity_fail_before_any_steps_run() {
    for source in [
        "show \"before\"\nset result to library integer.gcd using 1",
        "show \"before\"\nset result to library integer.is_even using \"2\"",
        "show \"before\"\nset result to library integer.is_divisible using 8, 2, 4",
    ] {
        let result = run(source);
        assert!(!result.ok, "{source}");
        assert!(result.output.is_empty(), "{source}");
    }
}

#[test]
#[cfg(feature = "candidate-integer-helpers")]
fn primality_handles_carmichael_and_large_signed_range_values() {
    let source = r#"show library integer.is_prime using -7
show library integer.is_prime using 1
show library integer.is_prime using 2
show library integer.is_prime using 561
show library integer.is_prime using 3215031751
show library integer.is_prime using 2305843009213693951"#;
    let result = run(source);
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.output, b"no\nno\nyes\nno\nno\nyes\n");
}

#[test]
#[cfg(feature = "candidate-integer-helpers")]
fn repeated_euclidean_work_stops_at_the_shared_run_budget() {
    let source = "repeat 20000 times\nset result to library integer.gcd using 4660046610375530309, 2880067194370816120\nend repeat";
    let result = run(source);
    assert!(!result.ok);
    assert!(result.message.contains("step limit"), "{}", result.message);
    assert!(result.output.is_empty());
}
