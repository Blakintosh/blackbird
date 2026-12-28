use super::*;
use crate::steam::EResult;

fn ready() -> PublishFlow {
    let mut flow = PublishFlow::new();
    flow.update(Event::ChecksChanged { blockers: 0, busy: None, pulling: false });
    assert_eq!(flow.state(), &PublishState::Ready);
    flow
}

fn publish(file_id: Option<u64>) -> Event {
    Event::Publish { file_id, pending_key: "mod:demo|stable".into(), name: "Demo".into() }
}

/// Publishes, with the project still fine when it's looked at again.
fn begin(flow: &mut PublishFlow, file_id: Option<u64>) -> Vec<Effect> {
    assert_eq!(flow.update(publish(file_id)), [Effect::Recheck]);
    flow.update(Event::Rechecked { blockers: 0 })
}

fn started() -> Event {
    Event::SteamStarted { ok: true, detail: "Steam API initialized.".into() }
}

fn created(file_id: u64) -> Event {
    Event::Created(Ok(CreateResult { file_id, needs_legal_agreement: false, result: EResult::OK }))
}

fn ok_upload() -> Event {
    Event::Uploaded(Ok(UpdateResult {
        result: EResult::OK,
        needs_legal_agreement: false,
        rejected_field: None,
        timed_out: false,
    }))
}

#[test]
fn bb_ws_flow_checks_gate_publishing() {
    let mut flow = PublishFlow::new();
    assert!(!flow.can_publish());
    flow.update(Event::ChecksChanged { blockers: 2, busy: Some("Wait for the build to finish."), pulling: true });
    assert_eq!(
        flow.state(),
        &PublishState::Preflight { reason: "Publishing unlocks once the pull from Workshop finishes." }
    );
    flow.update(Event::ChecksChanged { blockers: 2, busy: Some("Wait for the build to finish."), pulling: false });
    assert_eq!(flow.state(), &PublishState::Preflight { reason: "Wait for the build to finish." });
    flow.update(Event::ChecksChanged { blockers: 2, busy: None, pulling: false });
    assert_eq!(flow.state(), &PublishState::Preflight { reason: "Fix the marked issues to publish." });
    assert!(flow.update(publish(None)).is_empty(), "a locked flow ignores Publish");
    flow.update(Event::ChecksChanged { blockers: 0, busy: None, pulling: false });
    assert!(flow.can_publish());
}

#[test]
fn a_project_that_changed_since_publish_opened_isnt_uploaded() {
    let mut flow = ready();
    flow.update(publish(None));
    assert!(flow.is_uploading(), "the form is locked while the project is looked at");
    let effects = flow.update(Event::Rechecked { blockers: 1 });
    assert_eq!(effects, [Effect::Finished("Couldn't publish Demo to the Workshop.".into())]);
    assert!(matches!(flow.state(), PublishState::Failed { step: Step::Check, .. }));
    assert!(!flow.can_publish());
    flow.update(Event::ChecksChanged { blockers: 0, busy: None, pulling: false });
    assert_eq!(begin(&mut flow, None), [Effect::StartSteam]);
}

#[test]
fn bb_ws_flow_new_item_runs_every_step() {
    let mut flow = ready();
    assert_eq!(begin(&mut flow, None), [Effect::StartSteam]);
    assert_eq!(flow.status_text().as_deref(), Some("Creating Workshop item…"));
    assert!(flow.is_uploading());
    assert_eq!(flow.update(started()), [Effect::CreateItem { pending_key: "mod:demo|stable".into() }]);
    assert_eq!(flow.state(), &PublishState::CreatingItem);
    assert_eq!(flow.update(created(77)), [Effect::Prepare { file_id: 77 }]);
    assert_eq!(flow.update(Event::Prepared(Ok(()))), [Effect::Upload { file_id: 77 }]);

    let progress = |stage, percent| Event::Progress(UploadProgress { stage, percent });
    flow.update(progress(UploadStage::Preparing, None));
    assert_eq!(flow.status_text().as_deref(), Some("Preparing upload…"));
    flow.update(progress(UploadStage::Uploading, Some(42)));
    assert_eq!(
        flow.state(),
        &PublishState::Uploading { file_id: 77, stage: UploadStage::Uploading, percent: Some(42) }
    );
    assert_eq!(flow.status_text().as_deref(), Some("Uploading · 42%"));
    assert_eq!(flow.progress_percent(), Some(42));
    flow.update(progress(UploadStage::Uploading, None));
    assert_eq!(flow.status_text().as_deref(), Some("Uploading…"));
    assert_eq!(flow.progress_percent(), None);
    flow.update(progress(UploadStage::Finishing, None));
    assert_eq!((flow.status_text().as_deref(), flow.progress_percent()), (Some("Finishing upload…"), Some(100)));

    assert_eq!(
        flow.update(ok_upload()),
        [Effect::ClearChangelog, Effect::Finished("Published Demo to the Workshop.".into())]
    );
    assert_eq!(flow.state(), &PublishState::Published { file_id: 77, needs_legal_agreement: false });
    assert_eq!(flow.status_text().as_deref(), Some("Published to Steam Workshop"));
    assert!(!flow.is_uploading());

    // It says so until the user moves on: what's in the form then isn't what went up.
    flow.update(Event::ChecksChanged { blockers: 0, busy: None, pulling: false });
    assert!(matches!(flow.state(), PublishState::Published { .. }));
    flow.update(Event::Edited);
    assert_eq!((flow.state(), flow.status_text()), (&PublishState::Ready, None));
}

#[test]
fn bb_ws_flow_existing_item_skips_create_and_keeps_the_agreement_flag() {
    let mut flow = ready();
    begin(&mut flow, Some(5));
    assert_eq!(flow.status_text().as_deref(), Some("Preparing upload…"));
    assert_eq!(flow.update(started()), [Effect::Prepare { file_id: 5 }]);
    flow.update(Event::Prepared(Ok(())));
    flow.update(Event::Uploaded(Ok(UpdateResult { needs_legal_agreement: true, ..UpdateResult::of(EResult::OK) })));
    assert_eq!(flow.state(), &PublishState::Published { file_id: 5, needs_legal_agreement: true });
    assert_eq!(
        flow.status_text().as_deref(),
        Some("Published. Steam hides it until you accept the Workshop agreement.")
    );
}

#[test]
fn bb_ws_flow_steam_down_fails_at_connect_and_retry_resumes() {
    let mut flow = ready();
    begin(&mut flow, None);
    let effects = flow.update(Event::SteamStarted { ok: false, detail: "SteamAPI.Init() returned false.".into() });
    assert_eq!(effects, [Effect::Finished("Couldn't publish Demo to the Workshop.".into())]);
    assert_eq!(
        flow.state(),
        &PublishState::Failed {
            step: Step::Connect,
            error: "Steam isn't running, so nothing was uploaded. Start Steam and sign in, then try again.".into(),
            detail: Some("SteamAPI.Init() returned false.".into()),
            retryable: true,
            stopped: false,
        }
    );
    assert!(flow.can_publish());
    assert_eq!(begin(&mut flow, None), [Effect::StartSteam]);
}

#[test]
fn bb_ws_02_flow_create_timeout_then_retry_creates_under_the_same_key() {
    let mut flow = ready();
    begin(&mut flow, None);
    flow.update(started());
    flow.update(Event::Created(Err(CreateError::TimedOut)));
    let PublishState::Failed { step, error, retryable, stopped, .. } = flow.state().clone() else { unreachable!() };
    assert_eq!((step, retryable, stopped), (Step::CreateItem, true, false));
    assert_eq!(
        error,
        "Steam didn't confirm the new Workshop item in time. It may still have been created; publishing this version again uses it instead of creating another."
    );
    // The actor returns the pending item for the same key.
    begin(&mut flow, None);
    assert_eq!(flow.update(started()), [Effect::CreateItem { pending_key: "mod:demo|stable".into() }]);
    assert_eq!(flow.update(created(9)), [Effect::Prepare { file_id: 9 }]);
}

#[test]
fn bb_ws_flow_upload_failure_after_create_resumes_with_the_item() {
    let mut flow = ready();
    begin(&mut flow, None);
    flow.update(started());
    flow.update(created(9));
    flow.update(Event::Prepared(Ok(())));
    flow.update(Event::Uploaded(Ok(UpdateResult::of(EResult::FAIL))));
    assert_eq!(
        flow.state(),
        &PublishState::Failed {
            step: Step::Upload,
            error: "The upload to Workshop item 9 didn't finish. Steam returned an error (Fail).".into(),
            detail: Some("k_EResultFail".into()),
            retryable: true,
            stopped: false,
        }
    );
    // The Prepare effect saved ID 9 into the draft, so publishing again passes it and skips the create.
    begin(&mut flow, Some(9));
    assert_eq!(flow.update(started()), [Effect::Prepare { file_id: 9 }]);
}

#[test]
fn bb_ws_flow_every_failure_text() {
    let run_to_upload = || {
        let mut flow = ready();
        begin(&mut flow, Some(3));
        flow.update(started());
        flow.update(Event::Prepared(Ok(())));
        flow
    };
    let error_of = |flow: &PublishFlow| match flow.state() {
        PublishState::Failed { error, retryable, stopped, .. } => (error.clone(), *retryable, *stopped),
        other => unreachable!("{other:?}"),
    };

    let mut flow = run_to_upload();
    flow.update(Event::Uploaded(Ok(UpdateResult { timed_out: true, ..UpdateResult::of(EResult::TIMEOUT) })));
    assert_eq!(
        error_of(&flow).0,
        "Steam hasn't confirmed the upload after 30 minutes, and may still finish it. Building and publishing unlock when it does. If it never does, check the Workshop page and restart Blackbird."
    );

    let mut flow = run_to_upload();
    flow.update(Event::Uploaded(Ok(UpdateResult {
        rejected_field: Some("thumbnail"),
        ..UpdateResult::of(EResult::INVALID_PARAM)
    })));
    assert_eq!(
        error_of(&flow),
        ("Steam refused the thumbnail, so nothing was uploaded. Check it, then try again.".into(), false, false)
    );

    let mut flow = run_to_upload();
    flow.update(Event::Uploaded(Err(UpdateError::PreviewQuery)));
    assert_eq!(
        error_of(&flow).0,
        "Steam didn't say which gallery images the Workshop item already has, so nothing was uploaded. Try again."
    );

    let mut flow = ready();
    begin(&mut flow, None);
    flow.update(started());
    flow.update(Event::Created(Ok(CreateResult {
        file_id: 0,
        needs_legal_agreement: false,
        result: EResult::NOT_LOGGED_ON,
    })));
    assert_eq!(
        error_of(&flow).0,
        "Steam didn't create the Workshop item, so nothing was uploaded. Steam isn't signed in. Sign in to Steam, then try again."
    );

    let mut flow = ready();
    begin(&mut flow, Some(3));
    flow.update(started());
    let corrupt = crate::files::WorkshopFileError::Corrupt { path: "C:\\p\\zone\\workshop.json".into() };
    flow.update(Event::Prepared(Err(PrepareFailure::from(&corrupt))));
    assert_eq!(
        error_of(&flow),
        ("Nothing was uploaded. workshop.json isn't valid JSON, so Blackbird won't overwrite it. Fix or delete it, then try again.".into(), false, false)
    );
    let stuck = crate::files::WorkshopFileError::StillInZone { name: "workshop_media".into() };
    assert_eq!(
        PrepareFailure::from(&stuck).message,
        "workshop_media is still in the zone folder, so nothing was uploaded (it would ship to subscribers). Close anything using it, then try again."
    );
}

#[test]
fn bb_ws_09_cancel_stops_each_step() {
    // While creating: Steam's call is cancelled, and the actor's answer ends the run as stopped.
    let mut flow = ready();
    begin(&mut flow, None);
    flow.update(started());
    assert_eq!(flow.update(Event::Cancel), [Effect::CancelSteam]);
    assert_eq!(
        flow.update(Event::Created(Err(CreateError::Cancelled))),
        [Effect::Finished("Stopped publishing Demo.".into())]
    );
    assert!(matches!(flow.state(), PublishState::Failed { step: Step::CreateItem, stopped: true, error, .. }
        if error.starts_with("Stopped while Steam was creating the Workshop item.")));

    // While uploading.
    let mut flow = ready();
    begin(&mut flow, Some(3));
    flow.update(started());
    flow.update(Event::Prepared(Ok(())));
    assert_eq!(flow.update(Event::Cancel), [Effect::CancelSteam]);
    flow.update(Event::Uploaded(Err(UpdateError::StillFinishing)));
    assert!(
        matches!(flow.state(), PublishState::Failed { step: Step::Upload, stopped: true, error, .. } if error.contains("Steam can't cancel an upload it has started"))
    );

    // While connecting or preparing: no Steam call to cancel; the next answer stops the run.
    let mut flow = ready();
    begin(&mut flow, Some(3));
    assert!(flow.update(Event::Cancel).is_empty());
    flow.update(started());
    assert!(matches!(flow.state(), PublishState::Failed { step: Step::Connect, stopped: true, error, .. }
        if error == "Stopped before anything was uploaded."));

    // Not uploading: Cancel does nothing.
    let mut flow = ready();
    assert!(flow.update(Event::Cancel).is_empty());
    assert_eq!(flow.state(), &PublishState::Ready);
}

#[test]
fn bb_ws_flow_stray_events_are_ignored() {
    let mut flow = ready();
    assert!(flow.update(created(1)).is_empty());
    assert!(flow.update(ok_upload()).is_empty());
    assert_eq!(flow.state(), &PublishState::Ready);
}

#[test]
fn bb_ws_flow_going_public_asks_once() {
    assert_eq!(publish_confirmation(Visibility::Private, true, None, "X"), None);
    assert_eq!(publish_confirmation(Visibility::Public, false, Some(Visibility::Public), "X"), None);
    let new = publish_confirmation(Visibility::Public, true, None, " Demo ").unwrap();
    assert_eq!(new.heading, "Create a public Workshop item?");
    assert_eq!(
        new.message,
        "Blackbird creates a new item on Steam Workshop under your account and uploads \u{201C}Demo\u{201D} to it. It's public straight away: anyone on Steam can find and subscribe to it."
    );
    let update = publish_confirmation(Visibility::Public, false, Some(Visibility::Unlisted), "").unwrap();
    assert_eq!(update.message, "After this update, anyone on Steam can find and subscribe to this project.");
    assert_eq!(update.button, "Publish update");
}
