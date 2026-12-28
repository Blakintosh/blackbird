use super::*;
use crate::components::spec::{DRAGON, STOCK_LIBRARY};

fn item(spec: &'static ComponentSpec, latest: &str) -> UpdateItem {
    UpdateItem {
        spec,
        current: Some("1.0.0".into()),
        latest: latest.into(),
        notes: Some("• Faster".into()),
        page_url: Some(spec.release_page(latest)),
        bundle_url: "https://x/b.zip".into(),
        bundle_size: 10,
        digest: "ab".repeat(32),
        replaces: String::new(),
        bundle_path: None,
        state: ItemState::Available,
        progress: 0.0,
        error: String::new(),
    }
}

fn step(
    m: &ComponentUpdates,
    events: impl IntoIterator<Item = ComponentEvent>,
) -> (ComponentUpdates, Vec<ComponentEffect>) {
    let mut m = m.clone();
    let mut all = Vec::new();
    for e in events {
        let (next, fx) = m.reduce(e);
        m = next;
        all.extend(fx);
    }
    (m, all)
}

fn downloaded(id: &str) -> ComponentEvent {
    ComponentEvent::Downloaded { id: id.into(), result: Ok(PathBuf::from(format!("C:\\t\\{id}.zip"))) }
}

/// The answer to the look the watcher last asked for.
fn watch(m: &ComponentUpdates, blocker: Option<&str>) -> ComponentEvent {
    ComponentEvent::BlockerProbed { round: m.watch_round, blocker: blocker.map(String::from) }
}

/// Install pressed (for one component, or all), and what the first look says.
fn install(m: &ComponentUpdates, id: Option<&str>, blocker: Option<&str>) -> (ComponentUpdates, Vec<ComponentEffect>) {
    let (m, mut fx) = step(m, [ComponentEvent::Install { id: id.map(String::from) }]);
    let (m, more) = step(&m, [watch(&m, blocker)]);
    fx.extend(more);
    (m, fx)
}

/// Checked with Dragon and Stock Library updates, both downloaded: Ready.
fn ready() -> ComponentUpdates {
    let (m, _) = step(
        &ComponentUpdates::default(),
        [
            ComponentEvent::Check { user_asked: false, enabled: true },
            ComponentEvent::BusyProbed(None),
            ComponentEvent::Checked {
                updates: vec![item(&DRAGON, "1.0.1"), item(&STOCK_LIBRARY, "1.0.1")],
                summary: "s".into(),
            },
            downloaded("dragon"),
            downloaded("stocklib"),
        ],
    );
    m
}

#[test]
fn bb_comp_12_automatic_check_respects_the_setting() {
    let (m, fx) = step(&ComponentUpdates::default(), [ComponentEvent::Check { user_asked: false, enabled: false }]);
    assert_eq!((m.phase(), fx.len()), (ComponentPhase::Idle, 0));
    let (m, fx) = step(&ComponentUpdates::default(), [ComponentEvent::Check { user_asked: true, enabled: false }]);
    assert_eq!(m.phase(), ComponentPhase::Checking);
    assert_eq!(fx, vec![ComponentEffect::ProbeBusy { after: Duration::ZERO }]);
}

#[test]
fn bb_comp_10_check_waits_for_a_build() {
    let (m, fx) = step(
        &ComponentUpdates::default(),
        [
            ComponentEvent::Check { user_asked: true, enabled: true },
            ComponentEvent::BusyProbed(Some("a build is running".into())),
        ],
    );
    assert_eq!(m.status_text(), "Waiting to check: a build is running");
    assert_eq!(fx[1], ComponentEffect::ProbeBusy { after: Duration::from_secs(5) });
    let (m, fx) = step(&m, [ComponentEvent::BusyProbed(None)]);
    assert_eq!(fx, vec![ComponentEffect::RunChecks { user_asked: true }]);
    assert_eq!(m.status_text(), "Checking for updates…");
    let (m, _) = step(&m, [ComponentEvent::Checked { updates: vec![], summary: "Dragon is up to date.".into() }]);
    assert_eq!((m.phase(), m.status_text()), (ComponentPhase::Idle, "Dragon is up to date."));
}

#[test]
fn bb_comp_11_download_then_ready_texts() {
    let (m, fx) = step(
        &ComponentUpdates::default(),
        [
            ComponentEvent::Check { user_asked: false, enabled: true },
            ComponentEvent::BusyProbed(None),
            ComponentEvent::Checked {
                updates: vec![item(&DRAGON, "1.0.1"), item(&STOCK_LIBRARY, "1.0.2")],
                summary: "s".into(),
            },
        ],
    );
    assert_eq!(m.phase(), ComponentPhase::Downloading);
    assert!(matches!(&fx[2], ComponentEffect::Download(i) if i.id() == "dragon"));
    assert_eq!(
        (m.chip_text().as_str(), m.title().as_str()),
        ("Downloading…", "Downloading Dragon 1.0.1 and Stock Library 1.0.2…")
    );
    let (m, _) = step(&m, [ComponentEvent::DownloadProgress { id: "dragon".into(), progress: 0.426 }]);
    assert_eq!(m.find("dragon").unwrap().state_text(), "Downloading… 42%");
    assert!((m.progress() - 0.213).abs() < 1e-9);
    let (m, fx) = step(&m, [downloaded("dragon")]);
    assert!(matches!(&fx[0], ComponentEffect::Download(i) if i.id() == "stocklib"));
    let (m, fx) = step(&m, [downloaded("stocklib")]);
    assert_eq!(m.phase(), ComponentPhase::Ready);
    assert_eq!(
        fx,
        vec![ComponentEffect::ProbeBlocker {
            ids: vec!["dragon".into(), "stocklib".into()],
            after: Duration::ZERO,
            round: 1
        }]
    );
    assert_eq!(m.chip_text(), "2 component updates");
    assert_eq!(m.title(), "Dragon 1.0.1 and Stock Library 1.0.2 are available");
    assert_eq!(m.detail(), "You have Dragon 1.0.0 and Stock Library 1.0.0.");
    assert_eq!((m.install_text(), m.later_text()), ("Install", "Later"));
    assert!(m.is_shown() && m.is_pending() && m.shows_notes() && m.can_install());
    assert_eq!(m.find("dragon").unwrap().state_text(), "1.0.1 available · you have 1.0.0");
    assert_eq!(
        m.find("dragon").unwrap().notes_link(),
        Some("https://github.com/Blakintosh/dragon-releases/releases/tag/v1.0.1")
    );
}

#[test]
fn bb_comp_10_watch_polls_2s_or_6s() {
    let m = ready();
    let (m, fx) = step(&m, [watch(&m, None)]);
    assert!(matches!(&fx[0], ComponentEffect::ProbeBlocker { after, .. } if *after == Duration::from_secs(6)));
    let (m, fx) = step(&m, [watch(&m, Some("A build is running. It installs when that finishes."))]);
    assert!(matches!(&fx[0], ComponentEffect::ProbeBlocker { after, .. } if *after == Duration::from_secs(2)));
    assert_eq!(
        (m.install_text(), m.install_tip()),
        ("Install when free", Some("A build is running. It installs when that finishes."))
    );
    assert_eq!(m.detail(), "A build is running. It installs when that finishes.");
}

#[test]
fn bb_comp_10_install_waits_while_busy_then_installs() {
    let m = ready();
    let (m, fx) = step(&m, [ComponentEvent::Install { id: None }]);
    assert_eq!(
        fx,
        vec![ComponentEffect::ProbeBlocker {
            ids: vec!["dragon".into(), "stocklib".into()],
            after: Duration::ZERO,
            round: 2,
        }]
    );
    // Nothing shows a wait until there is something to wait for.
    let texts = |m: &ComponentUpdates| (m.chip_text(), m.title(), m.detail(), m.install_text(), m.later_text());
    assert_eq!((texts(&m), m.row_blocked()), (texts(&ready()), None));
    let busy = "Dragon is linking right now. It installs when the link finishes.";
    let (m, _) = step(&m, [watch(&m, Some(busy))]);
    assert_eq!(m.phase(), ComponentPhase::Waiting);
    assert_eq!(
        (m.chip_text().as_str(), m.title().as_str()),
        ("Update waiting", "Dragon 1.0.1 and Stock Library 1.0.1 will install when it can")
    );
    assert_eq!((m.detail().as_str(), m.later_text(), m.status_text()), (busy, "Don't wait", busy));
    // Still busy: look again in 2 s. Then free: install.
    let (m, fx) = step(&m, [watch(&m, Some(busy))]);
    assert!(matches!(&fx[0], ComponentEffect::ProbeBlocker { after, .. } if *after == Duration::from_secs(2)));
    let (m, fx) = step(&m, [watch(&m, None)]);
    assert_eq!(m.phase(), ComponentPhase::Installing);
    assert!(matches!(&fx[0], ComponentEffect::Install(i) if i.id() == "dragon"));
    assert_eq!(
        (m.chip_text().as_str(), m.title().as_str()),
        ("Installing…", "Installing Dragon 1.0.1 and Stock Library 1.0.1…")
    );
    assert!(m.is_progress_indeterminate());
    let (m, fx) = step(&m, [ComponentEvent::Installed { id: "dragon".into(), error: None }]);
    assert!(matches!(&fx[0], ComponentEffect::Install(i) if i.id() == "stocklib"));
    let (m, fx) = step(&m, [ComponentEvent::Installed { id: "stocklib".into(), error: None }]);
    assert_eq!(fx, vec![ComponentEffect::NotifyInstalled]);
    assert_eq!(m.phase(), ComponentPhase::Installed);
    assert_eq!(
        (m.chip_text().as_str(), m.title().as_str()),
        ("Components updated", "Dragon 1.0.1 and Stock Library 1.0.1 are installed")
    );
    assert_eq!(m.detail(), "Blackbird uses the new version from the next build.");
    assert_eq!(m.status_text(), "Dragon 1.0.1 and Stock Library 1.0.1 are installed.");
    assert_eq!(m.later_text(), "Close");
    assert_eq!(m.find("dragon").unwrap().state_text(), "Updated to 1.0.1");
    // Closing the flyout acknowledges it.
    let (m, _) = step(&m, [ComponentEvent::Dismiss]);
    assert_eq!((m.phase(), m.items().len()), (ComponentPhase::Idle, 0));
}

#[test]
fn bb_comp_13_one_from_its_row_leaves_the_other_ready() {
    let m = ready();
    let (m, _) = install(&m, Some("stocklib"), None);
    assert_eq!(m.find("stocklib").unwrap().state, ItemState::Installing);
    assert_eq!(m.find("dragon").unwrap().state, ItemState::Ready);
    let (m, fx) = step(&m, [ComponentEvent::Installed { id: "stocklib".into(), error: None }]);
    assert_eq!(fx[0], ComponentEffect::NotifyInstalled);
    assert_eq!(m.phase(), ComponentPhase::Ready);
    assert_eq!(m.items().len(), 1);
    assert_eq!((m.chip_text().as_str(), m.title().as_str()), ("Dragon update", "Dragon 1.0.1 is available"));

    // Dragon is there, the Stock Library isn't yet: nothing can be installed until its download ends.
    let mut downloading = ready();
    downloading.item_mut("stocklib").unwrap().bundle_path = None;
    let (m, _) = downloading.reduce(ComponentEvent::Install { id: Some("stocklib".into()) });
    assert_eq!(m.row_blocked(), Some("Wait for the downloads to finish."));
    assert_eq!(m.title(), "Downloading Stock Library 1.0.1…");
    assert_eq!(m.reduce(ComponentEvent::Install { id: Some("dragon".into()) }).1, vec![]);
    // It fails for good. Dragon installs from its row without trying it again, and it still says what's wrong.
    let failed = ComponentEvent::Downloaded { id: "stocklib".into(), result: Err("the server answered 500".into()) };
    let (m, _) = step(&m, [failed]);
    assert_eq!((m.phase(), m.row_blocked()), (ComponentPhase::Failed, None));
    let (m, fx) = install(&m, Some("dragon"), None);
    assert!(
        matches!(&fx[..], [ComponentEffect::ProbeBlocker { ids, .. }, ComponentEffect::Install(i)]
            if ids == &["dragon"] && i.id() == "dragon"),
        "{fx:?}"
    );
    let (m, fx) = step(&m, [ComponentEvent::Installed { id: "dragon".into(), error: None }]);
    assert_eq!(fx, vec![ComponentEffect::NotifyInstalled]);
    assert_eq!((m.phase(), m.title().as_str()), (ComponentPhase::Failed, "Couldn't download Stock Library 1.0.1"));
    assert_eq!(m.detail(), "The server answered 500.");
    // Its own row tries only its own download again.
    let (_, fx) = step(&m, [ComponentEvent::Install { id: Some("stocklib".into()) }]);
    assert!(matches!(&fx[..], [ComponentEffect::Download(i)] if i.id() == "stocklib"), "{fx:?}");
}

#[test]
fn a_component_that_changed_since_the_check_is_checked_again() {
    let (m, _) = install(&ready(), None, None);
    let (m, fx) = step(&m, [ComponentEvent::Changed { id: "dragon".into() }]);
    assert!(m.find("dragon").is_none(), "its update is for a program that's gone");
    assert!(matches!(fx.last(), Some(ComponentEffect::Install(i)) if i.id() == "stocklib"), "{fx:?}");
    let (m, fx) = step(&m, [ComponentEvent::Installed { id: "stocklib".into(), error: None }]);
    assert_eq!(m.phase(), ComponentPhase::Checking);
    assert_eq!(fx, vec![ComponentEffect::NotifyInstalled, ComponentEffect::ProbeBusy { after: Duration::ZERO }]);
}

#[test]
fn a_lost_download_is_downloaded_again_before_the_next_install() {
    let (m, _) = install(&ready(), None, None);
    let (m, fx) = step(&m, [ComponentEvent::BundleLost { id: "dragon".into() }]);
    assert!(matches!(fx.last(), Some(ComponentEffect::Install(i)) if i.id() == "stocklib"), "{fx:?}");
    let (m, fx) = step(&m, [ComponentEvent::Installed { id: "stocklib".into(), error: None }]);
    assert_eq!(m.phase(), ComponentPhase::Downloading);
    assert!(
        matches!(fx.last(), Some(ComponentEffect::Download(i)) if i.id() == "dragon" && i.bundle_path.is_none()),
        "{fx:?}"
    );
    let (m, _) = step(&m, [downloaded("dragon")]);
    let (_, fx) = install(&m, None, None);
    assert!(matches!(fx.last(), Some(ComponentEffect::Install(i)) if i.id() == "dragon"), "{fx:?}");
}

#[test]
fn a_waiting_install_waits_only_for_what_it_replaces() {
    let m = ready();
    let before = watch(&m, None);
    let (m, fx) = install(&m, Some("stocklib"), Some("Radiant has it open."));
    assert!(matches!(fx.last(), Some(ComponentEffect::ProbeBlocker { ids, .. }) if ids == &["stocklib"]), "{fx:?}");
    // A look from before the install was asked for says nothing about it.
    let (m, fx) = step(&m, [before]);
    assert_eq!((m.phase(), fx.len()), (ComponentPhase::Waiting, 0));
    assert_eq!(m.title(), "Stock Library 1.0.1 will install when it can");
    let (m, _) = step(&m, [watch(&m, None)]);
    assert_eq!(m.find("stocklib").unwrap().state, ItemState::Installing);
    assert_eq!(m.title(), "Installing Stock Library 1.0.1…");
}

#[test]
fn bb_comp_11_failures_try_again_and_later() {
    let (m, fx) = step(
        &ComponentUpdates::default(),
        [
            ComponentEvent::Check { user_asked: false, enabled: true },
            ComponentEvent::BusyProbed(None),
            ComponentEvent::Checked { updates: vec![item(&DRAGON, "1.0.1")], summary: "s".into() },
            ComponentEvent::Downloaded {
                id: "dragon".into(),
                result: Err("the download didn't match its checksum, so it wasn't kept".into()),
            },
        ],
    );
    assert_eq!(m.phase(), ComponentPhase::Failed);
    assert_eq!(
        fx.last(),
        Some(&ComponentEffect::Log(
            "Download of Dragon 1.0.1 failed: the download didn't match its checksum, so it wasn't kept".into()
        ))
    );
    assert_eq!((m.chip_text().as_str(), m.title().as_str()), ("Update failed", "Couldn't download Dragon 1.0.1"));
    assert_eq!(m.detail(), "The download didn't match its checksum, so it wasn't kept.");
    assert_eq!(
        m.find("dragon").unwrap().state_text(),
        "Couldn't download Dragon 1.0.1. The download didn't match its checksum, so it wasn't kept."
    );
    assert_eq!((m.install_text(), m.shows_arrow()), ("Try again", false));
    // Try again downloads first.
    let (m, fx) = step(&m, [ComponentEvent::Install { id: None }]);
    assert_eq!(m.phase(), ComponentPhase::Downloading);
    assert!(matches!(&fx[0], ComponentEffect::Download(_)));
    assert_eq!(m.find("dragon").unwrap().error, "");

    // An install that fails.
    let (m, _) = step(&m, [downloaded("dragon")]);
    let (m, _) = install(&m, None, None);
    let (m, fx) = step(
        &m,
        [ComponentEvent::Installed {
            id: "dragon".into(),
            error: Some("The new Dragon didn't start. The old version was put back.".into()),
        }],
    );
    assert!(fx.is_empty());
    assert_eq!((m.phase(), m.title().as_str()), (ComponentPhase::Failed, "Couldn't update Dragon"));
    assert_eq!(m.detail(), "The new Dragon didn't start. The old version was put back.");

    // Later hides the chip until the next check, which shows it again.
    let (m, _) = step(&m, [ComponentEvent::Later]);
    assert!(!m.is_shown());
    let (m, fx) = step(&m, [ComponentEvent::Check { user_asked: true, enabled: true }]);
    // From Failed a check starts afresh.
    assert_eq!((m.phase(), fx), (ComponentPhase::Checking, vec![ComponentEffect::ProbeBusy { after: Duration::ZERO }]));
}

#[test]
fn bb_comp_11_later_while_waiting_stops_waiting() {
    // Before the first look has answered, Later stops the install too, whatever that look says.
    let (asked, _) = step(&ready(), [ComponentEvent::Install { id: None }]);
    for blocker in [Some("x"), None] {
        let (m, fx) = step(&asked, [ComponentEvent::Later, watch(&asked, blocker)]);
        assert_eq!((m.phase(), m.is_shown()), (ComponentPhase::Ready, false));
        assert!(!fx.iter().any(|e| matches!(e, ComponentEffect::Install(_))), "{fx:?}");
        assert_eq!(m.install_text(), "Install", "that look was for the install that's off");
    }

    let (m, _) = install(&ready(), None, Some("x"));
    let (m, _) = step(&m, [ComponentEvent::Later]);
    assert_eq!(m.phase(), ComponentPhase::Ready);
    assert!(!m.is_shown());
    assert_eq!((m.install_text(), m.status_text()), ("Install", ""));
    // Asked for again from Tools > Components, it can be told not to wait again.
    let (again, _) = install(&m, Some("dragon"), Some("x"));
    assert_eq!((again.phase(), again.is_shown(), again.later_text()), (ComponentPhase::Waiting, true, "Don't wait"));
    // A check the user asks for un-snoozes without starting another.
    let (m, fx) = step(&m, [ComponentEvent::Check { user_asked: true, enabled: true }]);
    assert!(m.is_shown() && fx.is_empty());
}

#[test]
fn bb_comp_11_single_item_texts_and_unknown_version() {
    let mut one = item(&DRAGON, "1.0.1");
    one.current = None;
    let (m, _) = step(
        &ComponentUpdates::default(),
        [
            ComponentEvent::Check { user_asked: false, enabled: true },
            ComponentEvent::BusyProbed(None),
            ComponentEvent::Checked { updates: vec![one], summary: "s".into() },
            downloaded("dragon"),
        ],
    );
    assert_eq!((m.chip_text().as_str(), m.title().as_str()), ("Dragon update", "Dragon 1.0.1 is available"));
    assert_eq!(m.detail(), "You have Dragon (unknown).");
    assert_eq!(m.find("dragon").unwrap().state_text(), "1.0.1 available");
}
