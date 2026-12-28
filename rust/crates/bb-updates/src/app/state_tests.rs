use super::*;
use crate::app::{CHECK_TITLE, Release};

fn release(version: &str) -> Release {
    Release {
        version: version.into(),
        page_url: "https://github.com/Blakintosh/blackbird/releases/tag/v1.3.0".into(),
        notes_preview: Some("• Faster".into()),
        bundle_name: format!("blackbird-{version}-win-x64.zip"),
        bundle_url: "https://x/b.zip".into(),
        bundle_size: 3 * 1_048_576,
        digest: Some("ab".repeat(32)),
        installer_url: None,
    }
}

fn run(model: &AppUpdater, events: impl IntoIterator<Item = UpdateEvent>) -> (AppUpdater, Vec<UpdateEffect>) {
    let mut model = model.clone();
    let mut all = Vec::new();
    for event in events {
        let (next, effects) = model.reduce(event);
        model = next;
        all.extend(effects);
    }
    (model, all)
}

fn updater() -> AppUpdater {
    AppUpdater::new("Blackbird", "1.2.0", None)
}

#[test]
fn bb_upd_03_check_then_up_to_date() {
    assert_eq!((updater().menu_status().as_str(), updater().is_shown()), ("Version 1.2.0", false));
    let (m, fx) = run(&updater(), [UpdateEvent::Check { user_asked: true }]);
    assert_eq!((m.state(), fx), (UpdateState::Checking, vec![UpdateEffect::Fetch]));
    assert_eq!((m.menu_status().as_str(), m.result_text().as_str()), ("Checking…", "Checking for updates…"));
    assert!(!m.check_now_enabled());
    let (m, fx) = run(&m, [UpdateEvent::Checked(Ok(release("1.2.0")))]);
    assert_eq!((m.state(), fx.len()), (UpdateState::UpToDate, 0));
    assert_eq!(m.menu_status(), "Up to date · 1.2.0");
    assert_eq!(m.result_text(), "You're up to date · 1.2.0");
}

#[test]
fn bb_upd_03_failed_check_shows_only_when_asked() {
    let error =
        UpdateError::new(CHECK_TITLE, "GitHub didn't answer in time.").brief("GitHub didn't answer").cause("timed out");
    let (m, fx) = run(&updater(), [UpdateEvent::Check { user_asked: true }, UpdateEvent::Checked(Err(error.clone()))]);
    assert_eq!(m.state(), UpdateState::CheckFailed);
    assert_eq!(fx[1], UpdateEffect::Log("Check failed: GitHub didn't answer in time. (timed out)".into()));
    assert_eq!(m.menu_status(), "Couldn't check · GitHub didn't answer");
    assert_eq!(m.menu_status_tip(), Some("GitHub didn't answer in time."));
    assert_eq!(m.result_text(), "Couldn't check for updates. GitHub didn't answer in time.");
    assert_eq!(m.check_now_text(), "Retry");
    assert!(m.menu_shows_warning());

    // Automatic: logged, and an earlier up to date stays.
    let (up, _) =
        run(&updater(), [UpdateEvent::Check { user_asked: false }, UpdateEvent::Checked(Ok(release("1.0.0")))]);
    let (m, fx) = run(&up, [UpdateEvent::Check { user_asked: false }, UpdateEvent::Checked(Err(error))]);
    assert_eq!(m.state(), UpdateState::UpToDate);
    assert_eq!(fx[1], UpdateEffect::Log("Automatic check failed: GitHub didn't answer in time. (timed out)".into()));
    let (m, _) = run(
        &updater(),
        [UpdateEvent::Check { user_asked: false }, UpdateEvent::Checked(Err(UpdateError::new(CHECK_TITLE, "x")))],
    );
    assert_eq!(m.state(), UpdateState::Idle);
}

#[test]
fn bb_upd_03_download_ready_install_on_close_and_exit() {
    let (m, fx) =
        run(&updater(), [UpdateEvent::Check { user_asked: false }, UpdateEvent::Checked(Ok(release("1.3.0")))]);
    assert_eq!(m.state(), UpdateState::Downloading);
    assert_eq!(fx[1], UpdateEffect::Download(release("1.3.0")));
    assert_eq!((m.chip_text(), m.title().as_str()), ("Downloading…", "Downloading Blackbird 1.3.0…"));
    assert_eq!(m.detail(), "0.0 of 3.0 MB");
    let (m, _) = run(&m, [UpdateEvent::Progress { received: 1_572_864, total: 3 * 1_048_576 }]);
    assert_eq!((m.detail().as_str(), m.progress()), ("1.5 of 3.0 MB", Some(0.5)));
    assert_eq!(m.menu_status(), "Downloading Blackbird 1.3.0…");

    let (m, _) = run(&m, [UpdateEvent::Downloaded(Ok(PathBuf::from("C:\\t\\b.zip")))]);
    assert_eq!(m.state(), UpdateState::Ready);
    assert_eq!(
        (m.chip_text(), m.title().as_str(), m.detail().as_str()),
        ("Update ready", "Blackbird 1.3.0 is ready", "You have 1.2.0.")
    );
    assert_eq!(m.notes(), "• Faster");
    assert!(m.is_pending() && m.has_release_link() && m.has_actions() && !m.shows_check_now());
    // A check while it waits only shows it.
    let (again, fx) = run(&m, [UpdateEvent::Check { user_asked: true }]);
    assert_eq!((again.state(), fx.len()), (UpdateState::Ready, 0));

    let (m, _) = run(&m, [UpdateEvent::InstallOnClose(true)]);
    assert_eq!((m.state(), m.chip_text()), (UpdateState::InstallOnClose, "Updates on close"));
    assert_eq!(m.detail(), "It installs when you close Blackbird.");
    assert_eq!(m.menu_status(), "Blackbird 1.3.0 installs on close");
    let (back, _) = run(&m, [UpdateEvent::InstallOnClose(false)]);
    assert_eq!(back.state(), UpdateState::Ready);
    let (_, fx) = run(&m, [UpdateEvent::Exit]);
    assert_eq!(fx, vec![UpdateEffect::SwapOnExit(PathBuf::from("C:\\t\\b.zip"))]);
}

#[test]
fn bb_upd_03_install_now_installed_and_relaunch() {
    let (m, _) = run(
        &updater(),
        [
            UpdateEvent::Check { user_asked: false },
            UpdateEvent::Checked(Ok(release("1.3.0"))),
            UpdateEvent::Downloaded(Ok(PathBuf::from("b.zip"))),
        ],
    );
    let (m, fx) = run(&m, [UpdateEvent::InstallNow]);
    assert!(m.is_installing() && !m.install_enabled());
    assert_eq!(fx, vec![UpdateEffect::Swap(PathBuf::from("b.zip"))]);
    let (twice, fx) = run(&m, [UpdateEvent::InstallNow]);
    assert!(fx.is_empty() && twice.is_installing());
    let (m, fx) = run(&m, [UpdateEvent::Swapped(None)]);
    assert_eq!((m.state(), fx), (UpdateState::Installed, vec![UpdateEffect::RequestRestart]));
    assert_eq!((m.chip_text(), m.title().as_str()), ("Restart to update", "Blackbird 1.3.0 is installed"));
    assert_eq!(m.detail(), "Restart Blackbird to start using it.");
    let (_, fx) = run(&m, [UpdateEvent::Exit]);
    assert_eq!(fx, vec![UpdateEffect::Relaunch]);
}

#[test]
fn bb_upd_03_install_and_download_failures() {
    let (ready, _) = run(
        &updater(),
        [
            UpdateEvent::Check { user_asked: false },
            UpdateEvent::Checked(Ok(release("1.3.0"))),
            UpdateEvent::Downloaded(Ok(PathBuf::from("b.zip"))),
        ],
    );
    let (m, _) = run(
        &ready,
        [
            UpdateEvent::InstallNow,
            UpdateEvent::Swapped(Some("A file was in use or couldn't be replaced. Nothing was changed.".into())),
        ],
    );
    assert_eq!(m.state(), UpdateState::InstallFailed);
    assert_eq!((m.chip_text(), m.title().as_str()), ("Update failed", "Couldn't install the update"));
    assert_eq!(m.detail(), "A file was in use or couldn't be replaced. Nothing was changed.");
    assert_eq!(m.menu_status(), "Couldn't install Blackbird 1.3.0");
    assert!(m.has_installer_link() && !m.can_retry());
    assert_eq!(
        (m.installer_link_text(), m.installer_url()),
        ("Open the release page", Some("https://github.com/Blakintosh/blackbird/releases/tag/v1.3.0"))
    );
    let (m, _) = run(&m, [UpdateEvent::Dismiss]);
    assert_eq!(m.state(), UpdateState::Idle);

    let (m, fx) = run(
        &updater(),
        [
            UpdateEvent::Check { user_asked: false },
            UpdateEvent::Checked(Ok(release("1.3.0"))),
            UpdateEvent::Downloaded(Err(download_error("The download didn't match its checksum, so it wasn't kept."))),
        ],
    );
    assert_eq!(m.state(), UpdateState::DownloadFailed);
    assert_eq!(
        fx.last(),
        Some(&UpdateEffect::Log("Download failed: The download didn't match its checksum, so it wasn't kept.".into()))
    );
    assert_eq!(
        (m.title().as_str(), m.menu_status().as_str()),
        ("Couldn't download the update", "Couldn't download Blackbird 1.3.0")
    );
    assert!(m.can_retry());
    let (m, fx) = run(&m, [UpdateEvent::Retry]);
    assert_eq!((m.state(), fx), (UpdateState::Downloading, vec![UpdateEffect::Download(release("1.3.0"))]));
}

#[test]
fn bb_upd_02_blocked_copy_never_installs() {
    let blocked = AppUpdater::new(
        "Blackbird",
        "1.2.0",
        Some("This copy isn't in a Black Ops III bin folder, so it can't update itself.".into()),
    );
    let (m, _) = run(
        &blocked,
        [
            UpdateEvent::Check { user_asked: false },
            UpdateEvent::Checked(Ok(release("1.3.0"))),
            UpdateEvent::Downloaded(Ok(PathBuf::from("b.zip"))),
        ],
    );
    assert!(m.is_install_blocked());
    let (m, fx) = run(&m, [UpdateEvent::InstallNow, UpdateEvent::InstallOnClose(true)]);
    assert_eq!((m.state(), fx.len()), (UpdateState::Ready, 0));
}

#[test]
fn stale_results_are_ignored() {
    let (m, fx) =
        run(&updater(), [UpdateEvent::Checked(Ok(release("9.0.0"))), UpdateEvent::Swapped(None), UpdateEvent::Retry]);
    assert_eq!((m.state(), fx.len()), (UpdateState::Idle, 0));
}

#[test]
fn an_exit_during_install_now_finishes_that_one_swap() {
    let bundle = PathBuf::from("C:\\t\\b.zip");
    let ready = [
        UpdateEvent::Check { user_asked: false },
        UpdateEvent::Checked(Ok(release("1.3.0"))),
        UpdateEvent::Downloaded(Ok(bundle.clone())),
    ];
    let (m, _) = run(&updater(), ready);
    // Install now overrides an earlier Install on close, which can't be asked for again while it runs.
    let (m, fx) = run(
        &m,
        [
            UpdateEvent::InstallOnClose(true),
            UpdateEvent::InstallNow,
            UpdateEvent::InstallOnClose(true),
            UpdateEvent::Exit,
        ],
    );
    assert_eq!(fx, [UpdateEffect::Swap(bundle), UpdateEffect::FinishSwap]);
    assert!(m.is_installing());
}
