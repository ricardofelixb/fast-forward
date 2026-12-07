//! Compare decoded stereo frames on a song beat grid.

use ff_dsp::compare_windows;

#[test]
fn compare_windows_isolates_one_change_across_both_channels() {
    let a = [[0.5; 2]; 12];
    let identical = compare_windows(&a, &a, 2, 120.0, 4.0, 28.0);
    assert!(identical.identical);
    assert_eq!(identical.windows, 3);
    assert_eq!(identical.changed.len(), 0);

    let mut b = a;
    b[4..8].fill([0.25, 0.5]);
    let report = compare_windows(&a, &b, 2, 120.0, 4.0, 28.0);
    assert!(!report.identical);
    assert_eq!(report.windows, 3);
    let [row] = report.changed.as_slice() else {
        panic!("expected one changed window, got {report:?}");
    };
    assert!((row.from - 32.0).abs() < 1e-9);
    assert!((row.to - 36.0).abs() < 1e-9);
    assert!((row.a_rms_dbfs.unwrap() - 20.0 * 0.5_f64.log10()).abs() < 1e-9);
    assert!((row.b_rms_dbfs.unwrap() - 10.0 * 0.15625_f64.log10()).abs() < 1e-9);
    assert!((row.level_change_db.unwrap() - 10.0 * 0.625_f64.log10()).abs() < 1e-9);
    assert!((row.residual_dbfs - 10.0 * 0.03125_f64.log10()).abs() < 1e-9);
}

#[test]
fn compare_windows_zero_pads_short_input_and_keeps_true_end() {
    let a = [[0.0; 2]; 5];
    let mut b = [[0.0; 2]; 6];
    let silent_tail = compare_windows(&a, &b, 4, 120.0, 2.0, 8.0);
    assert!(!silent_tail.identical);
    assert_eq!(silent_tail.windows, 2);
    assert_eq!(silent_tail.changed.len(), 0);

    b[5] = [1.0, 0.0];
    let report = compare_windows(&a, &b, 4, 120.0, 2.0, 8.0);
    assert!(!report.identical);
    assert_eq!(report.windows, 2);
    let [row] = report.changed.as_slice() else {
        panic!("expected one changed window, got {report:?}");
    };
    assert!((row.from - 10.0).abs() < 1e-9);
    assert!((row.to - 11.0).abs() < 1e-9);
    assert!(row.a_rms_dbfs.is_none());
    assert!(row.level_change_db.is_none());
    assert!((row.b_rms_dbfs.unwrap() - 10.0 * 0.25_f64.log10()).abs() < 1e-9);
    assert!((row.residual_dbfs - 10.0 * 0.25_f64.log10()).abs() < 1e-9);
}

#[test]
fn compare_windows_rounds_each_boundary_without_accumulating_drift() {
    let a = [[0.0; 2]; 10];
    let mut b = a;
    b[5] = [1.0; 2];
    let report = compare_windows(&a, &b, 5, 120.0, 1.0, 0.0);
    assert_eq!(report.windows, 4);
    let [row] = report.changed.as_slice() else {
        panic!("expected one changed window, got {report:?}");
    };
    assert!((row.from - 2.0).abs() < 1e-9);
    assert!((row.to - 3.0).abs() < 1e-9);
    assert!((row.residual_dbfs - 10.0 * (1.0_f64 / 3.0).log10()).abs() < 1e-9);
}
