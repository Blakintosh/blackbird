use std::path::PathBuf;
use std::time::Duration;

use super::*;
use crate::files::{DraftFiles, WorkshopItem};
use crate::saves::{DraftSaves, OnDisk};
use crate::steam::{
    Cancel, CreateError, CreateResult, SteamApi, SteamStatus, UpdateError, UpdateRequest, UploadProgress, UploadStage,
};

/// Real deadlines, so nothing times out unless a test says the time has passed.
fn quick() -> ActorConfig {
    ActorConfig { tick: Duration::from_millis(2), ..ActorConfig::default() }
}

/// Once Steam has been asked for `call` for the `nth` time, lets longer than any deadline pass.
fn time_out(control: &FakeControl, call: &str, nth: usize) {
    asked(control, call, nth);
    control.skip(Duration::from_secs(60 * 60));
}

/// Waits for Steam to be asked for `call` for the `nth` time. The actor sets a call's deadline before it asks.
fn asked(control: &FakeControl, call: &str, nth: usize) {
    let limit = Instant::now() + Duration::from_secs(20);
    while calls(control, call) < nth {
        assert!(Instant::now() < limit, "Steam was never asked for {call}: {:?}", control.log());
        std::thread::yield_now();
    }
}

fn calls(control: &FakeControl, call: &str) -> usize {
    control.log().iter().filter(|l| l.starts_with(call)).count()
}

fn started() -> (SteamActor, FakeControl) {
    let (steam, control) = FakeSteam::spawn(quick()).unwrap();
    assert!(steam.initialize().recv_blocking().unwrap());
    (steam, control)
}

fn request(file_id: u64) -> UpdateRequest {
    UpdateRequest {
        file_id,
        title: "Demo".into(),
        description: "Desc".into(),
        thumbnail: r"C:\m\thumb.png".into(),
        content_folder: PathBuf::from(r"C:\BO3\mods\demo\zone"),
        tags: vec!["Zombies".into(), "Map".into()],
        visibility: Visibility::Public,
        change_note: "Fixes".into(),
        preview_images: vec!["a.png".into(), "b.png".into(), "c.png".into()],
    }
}

/// What Steam has for `file_id`.
fn on_steam(file_id: u64, additional_previews: Vec<RemotePreview>) -> RemoteItem {
    let mut item = RemoteItem { additional_previews, ..RemoteItem::default() };
    item.metadata.publisher_id = file_id.to_string();
    item
}

fn preview(index: u32, kind: &str) -> RemotePreview {
    RemotePreview { index, url: format!("u{index}"), original_file_name: String::new(), preview_type: kind.into() }
}

#[test]
fn bb_ws_01_init_failure_is_retried_and_reported() {
    let (steam, control) = FakeSteam::spawn(quick()).unwrap();
    assert_eq!(steam.status(), SteamStatus::default());
    control.fail_init("SteamAPI.Init() returned false. Using C:\\bin\\steam\\steam_api64.dll.");
    assert!(!steam.initialize().recv_blocking().unwrap());
    assert!(!steam.status().initialized);
    assert!(steam.status().detail.starts_with("SteamAPI.Init() returned false."));
    // Nothing reaches Steam until it has started.
    let created = steam.create_item("mod:demo|stable", Cancel::new()).recv_blocking().unwrap().unwrap();
    assert_eq!(created, CreateResult { file_id: 0, needs_legal_agreement: false, result: EResult::NOT_LOGGED_ON });
    assert_eq!(
        steam.update_item(request(1), None, Cancel::new()).recv_blocking().unwrap().unwrap().result,
        EResult::NOT_LOGGED_ON
    );
    assert_eq!(steam.current_item(1, Cancel::new()).recv_blocking().unwrap(), None);

    control.allow_init();
    assert!(steam.initialize().recv_blocking().unwrap());
    assert!(steam.initialize().recv_blocking().unwrap(), "already running: no second attempt");
    assert_eq!(control.log().iter().filter(|l| *l == "Init").count(), 2);
    steam.shutdown();
    assert!(control.was_shut_down());
}

#[test]
fn bb_ws_02_create_survives_a_timeout_and_a_retry_reuses_the_item() {
    let (steam, control) = started();
    control.set_create_outcome(FakeOutcome::Hold);
    let key = "mod:demo|stable";
    let reply = steam.create_item(key, Cancel::new());
    time_out(&control, "CreateItem", 1);
    assert_eq!(reply.recv_blocking().unwrap(), Err(CreateError::TimedOut));

    // Steam creates it after all, while nobody waits.
    control.release_held();
    let retry = steam.create_item("MOD:demo|STABLE", Cancel::new()).recv_blocking().unwrap().unwrap();
    assert_eq!(retry.file_id, 1000);
    assert_eq!(control.creates(), 1, "the retry reused the pending item");
    assert_eq!(control.log()[1], "CreateItem 311210", "items belong to Black Ops III's Workshop");

    // Another version gets its own item, which can be uploaded to; the used-up key creates afresh.
    control.set_create_outcome(FakeOutcome::Answer(EResult::OK));
    assert_eq!(steam.create_item("mod:demo|canary", Cancel::new()).recv_blocking().unwrap().unwrap().file_id, 1001);
    assert!(steam.update_item(request(1001), None, Cancel::new()).recv_blocking().unwrap().unwrap().succeeded());
    assert_eq!(steam.create_item(key, Cancel::new()).recv_blocking().unwrap().unwrap().file_id, 1002);
}

#[test]
fn bb_ws_02_cancelled_create_is_reused_and_other_keys_never_see_it() {
    let (steam, control) = started();
    control.set_create_outcome(FakeOutcome::Hold);
    let cancel = Cancel::new();
    let reply = steam.create_item("map:zm_x|stable", cancel.clone());
    asked(&control, "CreateItem", 1);
    cancel.cancel();
    assert_eq!(reply.recv_blocking().unwrap(), Err(CreateError::Cancelled));

    // Steam creates it while nobody waits; the same key picks it up, another key never sees it.
    control.release_held();
    control.set_create_outcome(FakeOutcome::Answer(EResult::OK));
    assert_eq!(steam.create_item("map:zm_x|stable", Cancel::new()).recv_blocking().unwrap().unwrap().file_id, 1000);
    assert_eq!(steam.create_item("map:zm_x|canary", Cancel::new()).recv_blocking().unwrap().unwrap().file_id, 1001);
    assert_eq!(control.creates(), 2);
}

#[test]
fn bb_ws_02_refused_and_lost_creates() {
    let (steam, control) = started();
    control.set_create_outcome(FakeOutcome::Answer(EResult::LIMIT_EXCEEDED));
    let refused = steam.create_item("k1", Cancel::new()).recv_blocking().unwrap().unwrap();
    assert_eq!((refused.file_id, refused.result), (0, EResult::LIMIT_EXCEEDED));
    control.set_create_outcome(FakeOutcome::IoFailure);
    let lost = steam.create_item("k2", Cancel::new()).recv_blocking().unwrap().unwrap();
    assert_eq!((lost.file_id, lost.result), (0, EResult::IO_FAILURE));
    control.set_create_outcome(FakeOutcome::Answer(EResult::OK));
    control.set_needs_legal_agreement(true);
    assert!(steam.create_item("k3", Cancel::new()).recv_blocking().unwrap().unwrap().needs_legal_agreement);
}

#[test]
fn bb_ws_03_update_sets_every_field_and_reports_stages() {
    let (steam, control) = started();
    control.put_item(on_steam(42, vec![preview(2, "Image"), preview(0, "Image")]));
    control.set_stages(&[
        (ItemUpdateStatus::PreparingConfig, 0, 0),
        (ItemUpdateStatus::PreparingContent, 0, 0),
        (ItemUpdateStatus::UploadingContent, 50, 200),
        (ItemUpdateStatus::UploadingContent, 51, 200),
        (ItemUpdateStatus::UploadingPreviewFile, 0, 0),
        (ItemUpdateStatus::UploadingContent, 300, 200),
        (ItemUpdateStatus::CommittingChanges, 0, 0),
    ]);
    let (tx, rx) = async_channel::unbounded();
    let result = steam.update_item(request(42), Some(tx), Cancel::new()).recv_blocking().unwrap().unwrap();
    assert!(result.succeeded());

    let progress: Vec<UploadProgress> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let p = |stage, percent| UploadProgress { stage, percent };
    assert_eq!(
        progress,
        [
            p(UploadStage::Preparing, None),
            p(UploadStage::Uploading, Some(25)),
            p(UploadStage::Uploading, None),
            p(UploadStage::Uploading, Some(100)),
            p(UploadStage::Finishing, None),
        ],
        "only changes are reported, floored to whole percent"
    );
    assert_eq!(
        control.log()[1..],
        [
            "Query 42 long=false",
            "ReleaseQuery 1",
            "StartItemUpdate 311210 42",
            "SetItemTitle Demo",
            "SetItemDescription Desc",
            r"SetItemPreview C:\m\thumb.png",
            r"SetItemContent C:\BO3\mods\demo\zone",
            "SetItemTags Zombies,Map",
            "SetItemVisibility Public",
            "UpdateItemPreviewFile 0 a.png",
            "UpdateItemPreviewFile 2 b.png",
            "AddItemPreviewFile c.png",
            "SubmitItemUpdate Fixes",
        ]
    );
}

#[test]
fn bb_ws_03_unknown_previews_are_queried_and_videos_kept() {
    let (steam, control) = started();
    control.put_item(on_steam(
        42,
        vec![preview(0, "Image"), preview(1, "YouTubeVideo"), preview(2, "Image"), preview(3, "")],
    ));
    let request = UpdateRequest { preview_images: vec!["x.png".into()], thumbnail: String::new(), ..request(42) };
    assert!(steam.update_item(request, None, Cancel::new()).recv_blocking().unwrap().unwrap().succeeded());
    let log = control.log();
    assert!(log.contains(&"Query 42 long=false".to_owned()));
    assert!(!log.iter().any(|l| l.starts_with("SetItemPreview")), "an empty thumbnail leaves Steam's");
    let gallery: Vec<_> = log.iter().filter(|l| l.contains("Preview")).cloned().collect();
    assert_eq!(gallery, ["UpdateItemPreviewFile 0 x.png", "RemoveItemPreview 2"]);
    assert!(log.iter().any(|l| l.starts_with("ReleaseQuery")));
}

#[test]
fn bb_ws_03_failures() {
    let (steam, control) = started();
    // Steam won't say which previews are images: nothing is uploaded.
    assert_eq!(
        steam.update_item(request(77), None, Cancel::new()).recv_blocking().unwrap(),
        Err(UpdateError::PreviewQuery)
    );
    control.put_item(on_steam(42, Vec::new()));

    // A refused field stops before anything is sent.
    control.reject_field(Some("thumbnail"));
    let refused = steam.update_item(request(42), None, Cancel::new()).recv_blocking().unwrap().unwrap();
    assert_eq!((refused.rejected_field, refused.result), (Some("thumbnail"), EResult::INVALID_PARAM));
    assert!(!refused.succeeded());
    assert!(!control.log().iter().any(|l| l.starts_with("SubmitItemUpdate")));
    control.reject_field(None);

    // A Steam error comes back as the result.
    control.set_submit_outcome(FakeOutcome::Answer(EResult::ACCESS_DENIED));
    let denied = steam.update_item(request(42), None, Cancel::new()).recv_blocking().unwrap().unwrap();
    assert_eq!(denied.result, EResult::ACCESS_DENIED);
}

#[test]
fn bb_ws_03_an_upload_nobody_waits_for_keeps_its_files_until_steam_answers() {
    let (steam, control) = started();
    control.put_item(on_steam(42, Vec::new()));
    // The project whose files are going up, and the draft that saves into them.
    let dir = tempfile::tempdir().unwrap();
    let zone = dir.path().join("demo").join("zone");
    let (draft, mut profiles) = DraftFiles::open(&zone).unwrap();
    let mut item = WorkshopItem { title: "As confirmed".into(), ..WorkshopItem::default() };
    draft.save(&mut profiles, &mut item).unwrap();
    let on_disk = || std::fs::read_to_string(zone.join("workshop.json")).unwrap();

    for (cancelled, nth) in [(true, 1), (false, 3)] {
        let mut saves = DraftSaves::default();
        saves.hold(());
        control.set_submit_outcome(FakeOutcome::Hold);
        let cancel = Cancel::new();
        let (tx, files) = async_channel::unbounded();
        let reply = steam.update_item(request(42), Some(tx), cancel.clone());
        if cancelled {
            asked(&control, "SubmitItemUpdate", nth);
            cancel.cancel();
            assert_eq!(reply.recv_blocking().unwrap(), Err(UpdateError::StillFinishing));
        } else {
            time_out(&control, "SubmitItemUpdate", nth);
            let timed_out = reply.recv_blocking().unwrap().unwrap();
            assert!(timed_out.timed_out && timed_out.result == EResult::TIMEOUT);
        }

        // Steam still has it: the files stay taken, and the item can't be sent again.
        let again = steam.update_item(request(42), None, Cancel::new()).recv_blocking().unwrap().unwrap();
        assert_eq!(again.result, EResult::BUSY);
        assert!(!files.is_closed());

        // An edit made now waits with it.
        let confirmed = on_disk();
        item.title = format!("Edit {nth}");
        saves.changed();
        assert!(!saves.begin());
        assert_eq!((saves.state(), on_disk()), (OnDisk::Waiting, confirmed));

        control.release_held();
        assert!(files.recv_blocking().is_err(), "the files are free once Steam answers");
        saves.release();
        assert!(saves.begin());
        draft.save(&mut profiles, &mut item).unwrap();
        saves.landed(Ok(()));
        assert_eq!(saves.state(), OnDisk::Yes);
        assert!(on_disk().contains(&item.title));
        control.set_submit_outcome(FakeOutcome::Answer(EResult::OK));
        // It got there, so publishing again replaces its images rather than adding them a second time.
        control.put_item(on_steam(42, vec![preview(0, "Image"), preview(1, "Image"), preview(2, "Image")]));
        let added = calls(&control, "AddItemPreviewFile");
        assert!(steam.update_item(request(42), None, Cancel::new()).recv_blocking().unwrap().unwrap().succeeded());
        assert_eq!(calls(&control, "SubmitItemUpdate"), nth + 1, "the refused one never reached Steam");
        assert_eq!(calls(&control, "AddItemPreviewFile"), added);
    }

    // Cancelled before Steam has it: nothing was sent, so nothing is left running.
    let cancel = Cancel::new();
    cancel.cancel();
    let reply = steam.update_item(request(42), None, cancel);
    assert_eq!(reply.recv_blocking().unwrap(), Err(UpdateError::Cancelled));
}

#[test]
fn bb_ws_04_current_item_for_pull_and_sync() {
    let (steam, control) = started();
    let mut item = RemoteItem::default();
    item.metadata.publisher_id = "42".into();
    item.metadata.title = "On Steam".into();
    item.thumbnail_url = "https://cdn/thumb".into();
    control.put_item(item.clone());
    assert_eq!(steam.current_item(42, Cancel::new()).recv_blocking().unwrap(), Some(item));
    assert_eq!(steam.current_item(43, Cancel::new()).recv_blocking().unwrap(), None);
    assert_eq!(steam.current_item(0, Cancel::new()).recv_blocking().unwrap(), None);
    assert!(control.log().contains(&"Query 42 long=true".to_owned()));
    control.hold_queries(true);
    let reply = steam.current_item(42, Cancel::new());
    time_out(&control, "Query", 3);
    assert_eq!(reply.recv_blocking().unwrap(), None, "a query that times out is None");
    assert_eq!(steam.page_url(42), "https://steamcommunity.com/sharedfiles/filedetails/?id=42");
}
