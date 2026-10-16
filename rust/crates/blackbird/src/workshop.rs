//! Steam for the Workshop (BB-WS-01): one Steam actor per process, created on first use. Steam itself starts lazily
//! on the actor's first `initialize`, as Mod Tools (455130), from `<exe dir>\steam\steam_api64.dll`.
//!
//! Debug builds started with `BLACKBIRD_FAKE_STEAM=1` get the scripted `FakeSteam` instead, so Chase sessions can
//! walk the whole publish flow without touching the real Workshop.

use std::sync::Arc;

use bb_workshop::steam::SteamApi;
use titanium::actions::gpui;
use titanium::prelude::*;

/// Steam, or why it couldn't be set up.
#[derive(Clone)]
pub enum SteamHandle {
    Ready(Arc<dyn SteamApi>),
    Unavailable(String),
}

struct Steam(SteamHandle);

impl gpui::Global for Steam {}

/// Exit: shuts Steam down if it was started (BB-BOOT-09).
pub fn shutdown(cx: &mut App) {
    if let Some(Steam(SteamHandle::Ready(actor))) = cx.try_global::<Steam>() {
        actor.shutdown();
    }
}

/// The process's Steam actor, created now if this is the first use. Creating it starts a thread, not Steam.
pub fn steam(cx: &mut App) -> SteamHandle {
    if let Some(steam) = cx.try_global::<Steam>() {
        return steam.0.clone();
    }
    let handle = spawn();
    cx.set_global(Steam(handle.clone()));
    handle
}

#[cfg(debug_assertions)]
fn fake_requested() -> bool {
    std::env::var("BLACKBIRD_FAKE_STEAM").is_ok_and(|v| v == "1")
}

fn spawn() -> SteamHandle {
    #[cfg(debug_assertions)]
    if fake_requested() {
        return spawn_fake();
    }
    #[cfg(windows)]
    {
        match bb_workshop::steam::DllBackend::spawn_actor() {
            Ok(actor) => SteamHandle::Ready(Arc::new(actor)),
            Err(error) => SteamHandle::Unavailable(format!("Steam couldn't start: {error}")),
        }
    }
    #[cfg(not(windows))]
    SteamHandle::Unavailable("Steam Workshop needs Windows.".into())
}

/// A fake Steam that creates item 1000, uploads in a couple of seconds with progress, and reports a different title
/// for item 1000 so the sync check and Pull from Workshop have something to show.
#[cfg(debug_assertions)]
fn spawn_fake() -> SteamHandle {
    use bb_workshop::model::{RemoteItem, WorkshopItem};
    use bb_workshop::steam::{ActorConfig, FakeSteam, ItemUpdateStatus};
    let config = ActorConfig { tick: std::time::Duration::from_millis(120), ..ActorConfig::default() };
    match FakeSteam::spawn(config) {
        Ok((actor, control)) => {
            let mut stages = vec![(ItemUpdateStatus::PreparingContent, 0, 0)];
            stages.extend((0..=10).map(|i| (ItemUpdateStatus::UploadingContent, i * 10, 100)));
            stages.push((ItemUpdateStatus::CommittingChanges, 0, 0));
            control.set_stages(&stages);
            let metadata = WorkshopItem {
                publisher_id: "1000".into(),
                title: "Title changed on Steam".into(),
                description: "Edited on the Workshop page.".into(),
                tags: "Map,Zombies".into(),
                visibility: "Private".into(),
                ..WorkshopItem::default()
            };
            control.put_item(RemoteItem { metadata, ..RemoteItem::default() });
            SteamHandle::Ready(Arc::new(actor))
        }
        Err(error) => SteamHandle::Unavailable(format!("Steam couldn't start: {error}")),
    }
}
