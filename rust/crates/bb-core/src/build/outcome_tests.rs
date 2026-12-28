use super::*;

fn link(linker: Linker, fell_back: bool, ran: bool) -> LinkOutcome {
    LinkOutcome { linker, fell_back, exit_code: 0, ran }
}

#[test]
fn bb_build_13_done_line_turns_a_nonzero_exit_into_errors() {
    assert!(is_done_line("done: 0m46.40s"));
    assert!(is_done_line("  DONE:12m3s  "));
    assert!(is_done_line("done:0m46s"));
    assert!(!is_done_line("done: 46.40s"));
    assert!(!is_done_line("done: 0m46.s"));
    assert!(!is_done_line("done: 0m46.40s extra"));
    assert!(!is_done_line("^1done: 0m46.40s"));
    assert!(!step_failed(1, Some("done: 0m46.40s")));
    assert!(step_failed(1, Some("^1ERROR: missing asset")));
    assert!(step_failed(1, None));
    assert!(!step_failed(0, None));
}

#[test]
fn bb_build_13_exit_zero_with_error_lines_completes_with_errors() {
    assert_eq!(build_status(true, false, false), (BuildStatus::Succeeded, "\nBuild completed successfully.\n"));
    assert_eq!(
        build_status(true, true, false),
        (BuildStatus::CompletedWithErrors, "\nBuild completed, but errors were reported in the log.\n")
    );
    assert_eq!(
        build_status(false, false, true),
        (BuildStatus::CompletedWithErrors, "\nBuild finished, but at least one step failed.\n")
    );
    assert_eq!(build_status(false, false, false), (BuildStatus::Failed, "\nBuild failed.\n"));
    assert_eq!(publish_prep_status(true, true), BuildStatus::PublishPrepWithErrors);
    assert_eq!(publish_prep_status(false, false), BuildStatus::PublishPrepFailed);
    assert_eq!(failed_to_run_line(false, "Access is denied."), "\nBuild failed to run: Access is denied.\n");
    assert_eq!(failed_to_run_line(true, "x"), "\nPrepare for publish failed to run: x\n");
}

#[test]
fn bb_build_13_counts_error_and_warning_lines_across_chunks() {
    let mut c = DiagnosticCounter::default();
    c.push("ok\r\n^1ERR");
    assert_eq!((c.errors, c.warnings), (0, 0));
    c.push("OR here\r\n^3warn ^1 both\n^3warn\n");
    assert_eq!((c.errors, c.warnings), (2, 1));
    c.push("^3 no newline yet");
    assert_eq!(c.warnings, 1);
}

#[test]
fn bb_build_13_status_lines() {
    assert_eq!(
        status_line(Some(BuildStatus::Succeeded), Some("linked with Dragon")),
        (Outcome::Succeeded, "Build succeeded · linked with Dragon".to_string())
    );
    assert_eq!(status_line(Some(BuildStatus::PublishPrepCancelled), None).1, "Prepare for publish cancelled");
    assert_eq!(status_line(BuildStatus::from_stored("weird"), Some("x")), (Outcome::None, "Ready".to_string()));
    assert_eq!(BuildStatus::from_stored("completed with errors"), Some(BuildStatus::CompletedWithErrors));
    assert_eq!(status_kind(Outcome::Cancelled, 3, 0), "");
    assert_eq!(status_kind(Outcome::Failed, 0, 0), "error");
    assert_eq!(status_kind(Outcome::Succeeded, 0, 2), "warning");
    assert_eq!(status_kind(Outcome::Succeeded, 0, 0), "success");
    assert_eq!(status_kind(Outcome::None, 1, 0), "error");
    assert_eq!(format_duration(500), "1s");
    assert_eq!(format_duration(2_500), "2s");
    assert_eq!(format_duration(42_400), "42s");
    assert_eq!(format_duration(125_000), "2m 5s");
    assert_eq!(last_build_summary("3 May 2026 at 14:02", "42s"), "Last build 3 May 2026 at 14:02 · 42s");
    assert_eq!(last_build_summary("3 May 2026 at 14:02", ""), "Last build 3 May 2026 at 14:02");
    assert_eq!(last_build_summary("", "42s"), "");
}

#[test]
fn bb_drag_06_linker_note() {
    assert_eq!(describe_linkers(&[]), None);
    assert_eq!(describe_linkers(&[link(Linker::Stock, false, false)]), None);
    assert_eq!(describe_linkers(&[link(Linker::Dragon, false, true)]), Some("linked with Dragon"));
    assert_eq!(
        describe_linkers(&[link(Linker::Stock, true, true)]),
        Some("linked with the stock linker (Dragon fell back)")
    );
    assert_eq!(describe_linkers(&[link(Linker::Stock, false, true)]), Some("linked with the stock linker"));
    assert_eq!(
        describe_linkers(&[link(Linker::Dragon, false, true), link(Linker::Stock, true, true)]),
        Some("linked with Dragon and the stock linker (Dragon fell back)")
    );
    assert_eq!(
        describe_linkers(&[link(Linker::Dragon, false, true), link(Linker::Stock, false, true)]),
        Some("linked with Dragon and the stock linker")
    );
}
