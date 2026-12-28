//! The publish flow's effects (C# `RunPublishFromDialogAsync`), the sync check and Pull from Workshop, and the
//! preflight rows' fix actions. Decisions are `bb_workshop::flow`'s; this runs what it asks for and feeds the
//! answers back.

use crate::guard::GuardedSpawn as _;
use bb_services::lease::Work;
use bb_workshop::files;
use bb_workshop::flow::{self, Effect, Event, PrepareFailure};
use bb_workshop::model::RemoteItem;
use bb_workshop::preflight::{ActionKind, Section, replace_section_check};
use bb_workshop::prepare::{Upload, prepare_upload};
use bb_workshop::steam::{Cancel, CreateResult, EResult, UpdateError, UpdateRequest, UploadProgress};
use bb_workshop::sync::{self, PullMessage};
use titanium::prelude::*;

use super::leave::{self, Leaving, Next};
use super::model::{PublishModel, SteamItem};
use crate::workshop::SteamHandle;

impl PublishModel {
    /// Publish (or publish again after a failure). Going public asks once first. What's on screen now is what goes up.
    pub(super) fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flow.can_publish() || self.pulling {
            return;
        }
        // A file picker still open belongs to the draft as it was.
        self.picker = None;
        let item = self.form_item_from(cx);
        let profile_id = self.active_profile().id.clone();
        self.upload = Some(Upload { profile_id, item: item.clone() });
        let file_id = item.published_file_id();
        let remote = self.steam_item.as_ref().filter(|s| Some(s.file_id) == file_id).and_then(|s| s.visibility);
        let Some(ask) = flow::publish_confirmation(item.visibility(), file_id.is_none(), remote, &item.title) else {
            return self.start(cx);
        };
        let this = cx.entity();
        window.defer(cx, move |window, cx| {
            titanium::overlay::confirm(
                window,
                cx,
                ask.heading,
                ask.message.clone(),
                Verb::new(ask.button),
                false,
                move |_, cx| {
                    this.update(cx, |m, cx| m.start(cx));
                },
            );
        });
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        // Taken before the first step and kept until the last: what's looked at is what goes up.
        let Some(upload) = &self.upload else { return };
        let title = upload.item.title.trim().to_owned();
        let name = if title.is_empty() { self.name.clone() } else { title };
        let pending_key = format!("{}|{}", self.project.key(), upload.profile_id);
        let file_id = upload.item.published_file_id();
        let held = match self.lease.take(Work::Upload) {
            Ok(held) => held,
            Err(work) => {
                self.show_error(work.wait(), None);
                return cx.notify();
            }
        };
        self.save_changes(cx);
        self.saves.hold(held);
        self.error = None;
        self.cancel = Cancel::new();
        let effects = self.flow.update(Event::Publish { file_id, pending_key, name });
        self.run_effects(effects, cx);
    }

    /// Cancel during the upload: Steam stops being waited on, but keeps the files until it's finished with them.
    pub(super) fn stop_upload(&mut self, cx: &mut Context<Self>) {
        let effects = self.flow.update(Event::Cancel);
        self.run_effects(effects, cx);
    }

    fn handle(&mut self, event: Event, cx: &mut Context<Self>) {
        let effects = self.flow.update(event);
        self.run_effects(effects, cx);
    }

    fn run_effects(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            self.run_effect(effect, cx);
        }
        // Builds and installs wait while an upload runs (BB-COMP-10).
        self.let_go(cx);
        self.bench.update(cx, |_, cx| cx.notify()).ok();
        if let flow::PublishState::Failed { error, detail, .. } = self.flow.state() {
            self.error = Some((error.clone(), detail.clone()));
        }
        cx.notify();
    }

    fn run_effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        let steam = match &self.steam {
            SteamHandle::Ready(steam) => Some(steam.clone()),
            SteamHandle::Unavailable(_) => None,
        };
        match effect {
            Effect::Recheck => self.look_again(
                |m, looked, cx| {
                    // Not knowing isn't clean.
                    let blockers = if looked { m.blockers() } else { 1 };
                    m.handle(Event::Rechecked { blockers }, cx);
                },
                cx,
            ),
            Effect::StartSteam => {
                let unavailable = match &self.steam {
                    SteamHandle::Unavailable(reason) => reason.clone(),
                    SteamHandle::Ready(_) => String::new(),
                };
                self.flow_task = Some(cx.spawn(async move |this, cx| {
                    let (ok, detail) = match steam {
                        Some(steam) => {
                            let ok = steam.initialize().recv().await.unwrap_or(false);
                            (ok, steam.status().detail)
                        }
                        None => (false, unavailable),
                    };
                    this.update(cx, |m, cx| m.handle(Event::SteamStarted { ok, detail }, cx)).ok();
                }));
            }
            Effect::CreateItem { pending_key } => {
                let cancel = self.cancel.clone();
                self.flow_task = Some(cx.spawn(async move |this, cx| {
                    let refused = Ok(CreateResult { file_id: 0, needs_legal_agreement: false, result: EResult::FAIL });
                    let created = match steam {
                        Some(steam) => steam.create_item(&pending_key, cancel).recv().await.unwrap_or(refused),
                        None => refused,
                    };
                    this.update(cx, |m, cx| m.handle(Event::Created(created), cx)).ok();
                }));
            }
            Effect::Prepare { file_id } => self.prepare(file_id, cx),
            Effect::Upload { file_id } => self.upload(file_id, steam.clone(), cx),
            Effect::CancelSteam => self.cancel.cancel(),
            Effect::ClearChangelog => {
                if let Some(upload) = &self.upload {
                    upload.published(&mut self.profiles);
                }
                // The form follows: nothing in it could change while this version was going up.
                let changelog = self.active_profile().item().changelog;
                let (input, window, entity) = (self.changelog.clone(), self.window_handle(), cx.entity());
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, cx| input.update(cx, |c, cx| c.set_value(changelog, window, cx)))
                        .ok();
                    entity.update(cx, |m, cx| m.save_now(cx));
                });
            }
            Effect::Finished(line) => {
                self.bench
                    .update(cx, |b, cx| {
                        b.status = Some(line.into());
                        cx.notify();
                    })
                    .ok();
            }
        }
    }

    /// The item's ID goes into the version that's going up, so a failed upload's retry updates it; then the draft saves
    /// and `zone` is cleared of Blackbird's files.
    fn prepare(&mut self, file_id: u64, cx: &mut Context<Self>) {
        let Some(upload) = &mut self.upload else { return };
        upload.assign(file_id, &mut self.profiles);
        let (files, profiles, item) = (self.files.clone(), self.profiles.clone(), upload.item.clone());
        self.saves.begin_upload();
        let prepared = bb_services::writes::queue(move || prepare_upload(&files, profiles, item));
        self.flow_task = Some(cx.spawn(async move |this, cx| {
            let prepared = prepared.done().await;
            this.update(cx, |m, cx| {
                let result = match prepared {
                    None => Err(PrepareFailure {
                        message: "Saving the draft stopped unexpectedly.".into(),
                        detail: String::new(),
                        changed_outside: false,
                    }),
                    Some(Ok(prepared)) => {
                        m.media_moved(&prepared.saved.moved, cx);
                        m.media_folder = prepared.saved.media_folder;
                        prepared.item.map(|item| {
                            if let Some(upload) = &mut m.upload {
                                upload.item = item;
                            }
                        })
                    }
                    Some(Err(failure)) => Err(failure),
                };
                m.handle(Event::Prepared(result.clone()), cx);
                // After a failure the new item's ID may not be on disk yet: closing or quitting saves it.
                m.landed(result, cx);
            })
            .ok();
        }));
    }

    fn upload(
        &mut self,
        file_id: u64,
        steam: Option<std::sync::Arc<dyn bb_workshop::steam::SteamApi>>,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.upload.as_ref().map(|u| u.item.clone()) else { return };
        // From here Steam's copy may change, whether or not anybody waits to hear.
        self.forget_steam();
        let request = UpdateRequest {
            file_id,
            title: item.title.clone(),
            description: item.description.clone(),
            thumbnail: item.thumbnail.clone(),
            content_folder: self.files.zone().to_owned(),
            tags: item.tag_list(),
            visibility: item.visibility(),
            change_note: item.changelog.clone(),
            preview_images: item.preview_image_list(),
        };
        let (sink, progress) = async_channel::unbounded::<UploadProgress>();
        // Steam can go on after the wait is stopped and the dialog closed. It's finished with the files when the channel
        // closes.
        self.steam_files = Some(cx.spawn(async move |this, cx| {
            while let Ok(p) = progress.recv().await {
                this.update(cx, |m, cx| m.handle(Event::Progress(p), cx)).ok();
            }
            this.update(cx, |m, cx| {
                m.steam_files = None;
                // "Still finishing it" stops being true here.
                if m.error.as_ref().is_some_and(|(error, _)| *error == UpdateError::StillFinishing.to_string()) {
                    m.show_status("Steam has finished with the stopped upload. Check the Workshop page.");
                }
                m.let_go(cx);
                m.bench.update(cx, |_, cx| cx.notify()).ok();
                cx.notify();
            })
            .ok();
        }));
        let cancel = self.cancel.clone();
        let visibility = item.visibility();
        self.flow_task = Some(cx.spawn(async move |this, cx| {
            let uploaded = match steam {
                Some(steam) => steam.update_item(request, Some(sink), cancel).recv().await,
                None => Err(bb_workshop::steam::SteamGone),
            };
            let uploaded = uploaded.unwrap_or_else(|gone| Err(gone.into()));
            this.update(cx, |m, cx| {
                if uploaded.as_ref().is_ok_and(|u| u.succeeded()) {
                    m.steam_item = Some(SteamItem { file_id, visibility: Some(visibility), query: None });
                }
                m.handle(Event::Uploaded(uploaded), cx);
            })
            .ok();
        }));
    }

    /// Nothing is known of Steam's copy any more, and a check or pull still running stops.
    fn forget_steam(&mut self) {
        self.steam_item = None;
        if self.draft_status == sync::SYNC_STATUS {
            self.draft_status.clear();
        }
        replace_section_check(&mut self.checks, Section::WorkshopSync, None);
    }

    /// The sync check: Steam's copy of the version that's showing, compared with the draft as it is now. A row appears
    /// only when they differ.
    pub(super) fn ask_steam(&mut self, cx: &mut Context<Self>) {
        // An upload or a pull is finding out for itself.
        if self.locked().is_some() {
            return;
        }
        self.forget_steam();
        let local = self.form_item_from(cx);
        let (Some(file_id), SteamHandle::Ready(steam)) = (local.published_file_id(), self.steam.clone()) else {
            return self.checks_changed(cx);
        };
        if !steam.status().initialized {
            return self.checks_changed(cx);
        }
        if self.error.is_none() && self.draft_status.is_empty() {
            self.draft_status = sync::SYNC_STATUS.into();
        }
        let query = cx.spawn(async move |this, cx| {
            let remote = steam.current_item(file_id, Cancel::new()).recv().await.ok().flatten();
            let thumbnail = local.thumbnail.clone();
            let thumb_exists =
                cx.guarded_spawn(async move { bb_services::tools::is_file(std::path::Path::new(&thumbnail)) }).await;
            this.update(cx, |m, cx| {
                if m.draft_status == sync::SYNC_STATUS {
                    m.draft_status.clear();
                }
                if let (Some(item), Some(remote)) = (&mut m.steam_item, &remote) {
                    item.visibility = Some(remote.metadata.visibility());
                    let row = sync::sync_row(&local, remote, thumb_exists);
                    replace_section_check(&mut m.checks, Section::WorkshopSync, row);
                }
                m.checks_changed(cx);
            })
            .ok();
        });
        self.steam_item = Some(SteamItem { file_id, visibility: None, query: Some(query) });
        self.checks_changed(cx);
    }

    /// Why a preflight row's button can't be used now. Looking at a file never has to wait.
    pub(super) fn action_locked(&self, kind: &ActionKind) -> Option<&'static str> {
        self.locked().filter(|_| !matches!(kind, ActionKind::OpenFolder(_) | ActionKind::OpenFile(_)))
    }

    /// A preflight row's button.
    pub(super) fn check_action(&mut self, kind: ActionKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.action_locked(&kind).is_some() {
            return;
        }
        match kind {
            ActionKind::OpenFolder(path) | ActionKind::OpenFile(path) => cx.open_with_system(&path),
            ActionKind::DismissInfo(title) => {
                self.checks.retain(|c| c.title != title);
                self.checks_changed(cx);
            }
            ActionKind::RetrySteam => self.retry_steam(cx),
            ActionKind::PullWorkshop => self.confirm_pull(window, cx),
            ActionKind::CleanXpaks => self.clean_xpaks(cx),
            ActionKind::KeepDraft => self.keep_changes(cx),
            ActionKind::LoadDraft => self.load_from_disk(cx),
            // These run in the main window, so Publish saves and closes first (one dialog at a time).
            ActionKind::SetupDoctor | ActionKind::BuildNow | ActionKind::ReadyForPublish => {
                let bench = self.bench.clone();
                let next: Next = std::rc::Rc::new(move |window, cx| {
                    bench
                        .update(cx, |b, cx| match kind {
                            ActionKind::SetupDoctor => b.run_command(crate::commands::Command::SetupDoctor, window, cx),
                            ActionKind::BuildNow => b.build_and_link(window, cx),
                            _ => b.prepare_for_publish(window, cx),
                        })
                        .ok();
                });
                let leaving = Leaving::Publish(cx.entity(), Some(next));
                window.defer(cx, move |window, cx| leave::leave(leaving, window, cx));
            }
        }
    }

    fn retry_steam(&mut self, cx: &mut Context<Self>) {
        let SteamHandle::Ready(steam) = self.steam.clone() else { return };
        self.show_status("Connecting to Steam…");
        self.fix_task = Some(cx.spawn(async move |this, cx| {
            let ok = steam.initialize().recv().await.unwrap_or(false);
            let detail = steam.status().detail;
            this.update(cx, |m, cx| {
                if ok {
                    m.checks.retain(|c| c.title != "Steam");
                    m.show_status("Connected to Steam");
                    m.ask_steam(cx);
                } else {
                    m.show_error("Steam still isn't running. Start Steam and sign in, then try again.", Some(detail));
                }
                m.checks_changed(cx);
            })
            .ok();
        }));
    }

    fn clean_xpaks(&mut self, cx: &mut Context<Self>) {
        let held = match self.lease.take(Work::Project) {
            Ok(held) => held,
            Err(work) => {
                self.show_error(work.wait(), None);
                return cx.notify();
            }
        };
        let folder = self.project.path.clone();
        self.fix_task = Some(cx.spawn(async move |this, cx| {
            let cleaned = cx
                .guarded_spawn(async move {
                    let _held = held;
                    bb_fsops::clean_xpaks(&folder, &bb_fsops::ShellRecycleBin, &|| true)
                })
                .await;
            this.update(cx, |m, cx| {
                match cleaned {
                    Ok(Some(moved)) => {
                        m.checks.retain(|c| c.title != "XPak cleanup");
                        m.show_status(format!(
                            "Moved {} XPak{} to the Recycle Bin",
                            bb_workshop::n0(moved),
                            if moved == 1 { "" } else { "s" }
                        ));
                    }
                    Ok(None) => m.show_status("Stopped cleaning. Nothing was deleted permanently."),
                    Err(error) => m.show_error("Couldn't move the XPaks to the Recycle Bin.", Some(error.to_string())),
                }
                m.checks_changed(cx);
            })
            .ok();
        }));
    }

    /// Replacing the draft can't be undone, so it asks once. Images already on disk stay.
    fn confirm_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file_id) = self.steam_item.as_ref().map(|s| s.file_id) else { return };
        let message = sync::pull_confirm_message(&self.active_profile().name);
        let this = cx.entity();
        window.defer(cx, move |window, cx| {
            titanium::overlay::confirm(
                window,
                cx,
                sync::PULL_CONFIRM_TITLE,
                message.clone(),
                Verb::new(sync::PULL_CONFIRM_BUTTON),
                true,
                move |_, cx| {
                    this.update(cx, |m, cx| m.pull(file_id, cx));
                },
            );
        });
    }

    /// Replaces the draft with Steam's copy of `file_id`, the item the user was asked about.
    fn pull(&mut self, file_id: u64, cx: &mut Context<Self>) {
        let SteamHandle::Ready(steam) = self.steam.clone() else { return };
        if self.locked().is_some() || self.steam_item.as_ref().is_none_or(|s| s.file_id != file_id) {
            return;
        }
        self.pulling = true;
        self.show_status(sync::PULLING_STATUS);
        self.checks_changed(cx);
        let local = self.form_item_from(cx);
        let media_folder = files::media_folder(self.files.zone());
        let query = cx.spawn(async move |this, cx| {
            let remote: Option<RemoteItem> = steam.current_item(file_id, Cancel::new()).recv().await.ok().flatten();
            let pulled = match remote {
                Some(remote) => {
                    let (thumb, gallery) = (local.thumbnail.clone(), local.preview_image_list());
                    let media = cx
                        .guarded_spawn({
                            let remote = remote.clone();
                            async move {
                                sync::download_workshop_media(
                                    &remote,
                                    &media_folder,
                                    &thumb,
                                    &gallery,
                                    &sync::UreqHttp::default(),
                                )
                            }
                        })
                        .await;
                    Some((remote, media))
                }
                None => None,
            };
            this.update(cx, |m, cx| m.pulled(local, pulled, cx)).ok();
        });
        if let Some(item) = &mut self.steam_item {
            item.query = Some(query);
        }
        cx.notify();
    }

    fn pulled(
        &mut self,
        mut draft: bb_workshop::model::WorkshopItem,
        pulled: Option<(RemoteItem, sync::PulledMedia)>,
        cx: &mut Context<Self>,
    ) {
        self.pulling = false;
        let Some((remote, media)) = pulled else {
            self.show_error(sync::PULL_READ_FAILED, None);
            return self.checks_changed(cx);
        };
        if let Some(item) = &mut self.steam_item {
            item.visibility = Some(remote.metadata.visibility());
        }
        self.flow.update(Event::Edited);
        sync::apply_pulled(&mut draft, &remote.metadata, &media);
        *self.profiles.profiles[self.active].item_mut() = draft;
        replace_section_check(&mut self.checks, Section::WorkshopSync, None);
        let window = self.window_handle();
        let entity = cx.entity();
        let message = sync::pull_message(&media);
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    entity.update(cx, |m, cx| {
                        m.load_form(window, cx);
                        m.refresh_checks(cx);
                        m.save_now(cx);
                        match message {
                            PullMessage::Status(status) => m.show_status(status),
                            PullMessage::Error { message, detail } => m.show_error(message, Some(detail)),
                        }
                        cx.notify();
                    })
                })
                .ok();
        });
        self.checks_changed(cx);
    }
}
