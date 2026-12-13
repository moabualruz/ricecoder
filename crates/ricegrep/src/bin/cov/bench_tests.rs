use super::*;

fn parse(args: &[&str]) -> Options {
    Options::from_args(args.iter().map(|a| a.to_string()))
}

#[test]
fn no_flags_defaults_to_running_the_suite() {
    let options = parse(&[]);
    assert!(options.run_suite);
    assert!(!options.run_load);
    assert_eq!(options.index_dir, PathBuf::from("target/index"));
    assert_eq!(options.benchmark_root, PathBuf::from("benchmark-results"));
    assert_eq!((options.load_workers, options.load_duration_secs), (4, 10));
}

#[test]
fn load_only_flag_does_not_enable_the_suite() {
    let options = parse(&["--load"]);
    assert!(options.run_load);
    assert!(!options.run_suite);
}

#[test]
fn flags_with_values_override_defaults() {
    let options = parse(&[
        "--index-dir",
        "/idx",
        "--benchmark-root",
        "/bench",
        "--suite",
        "--load",
        "--load-workers",
        "9",
        "--load-duration",
        "30",
    ]);
    assert_eq!(options.index_dir, PathBuf::from("/idx"));
    assert_eq!(options.benchmark_root, PathBuf::from("/bench"));
    assert!(options.run_suite && options.run_load);
    assert_eq!((options.load_workers, options.load_duration_secs), (9, 30));
}

#[test]
fn unparsable_numbers_and_unknown_flags_keep_defaults() {
    let options = parse(&["--load-workers", "many", "--load-duration", "-1", "--wat"]);
    assert_eq!((options.load_workers, options.load_duration_secs), (4, 10));
    assert!(options.run_suite);
}

#[test]
fn trailing_flag_without_value_is_ignored() {
    let options = parse(&["--index-dir"]);
    assert_eq!(options.index_dir, PathBuf::from("target/index"));
}
