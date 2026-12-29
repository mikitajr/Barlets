use std::process::Command;
#[test]
#[ignore = "runs a short visible, synthetic release profile"]
fn sample_collects_real_counters_and_reaps_the_window() {
    let result = Command::new(env!("CARGO_BIN_EXE_measure"))
        .args(["static", "5"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{err}");
    assert!(err.contains("frames=0 "), "{err}");
    let csv = String::from_utf8(result.stdout).unwrap();
    assert_eq!(csv.lines().count(), 3);
    for line in csv.lines().skip(1) {
        let cols: Vec<_> = line.split(',').collect();
        assert_eq!(cols[1], "barlets");
        assert!(cols[3].parse::<usize>().unwrap() > 0);
    }
}
