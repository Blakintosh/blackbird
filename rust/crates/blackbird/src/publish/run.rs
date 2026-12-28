//! The publish flow's effects (C# `RunPublishFromDialogAsync`), the sync check and Pull from Workshop, and the
//! preflight rows' fix actions. Decisions are `bb_workshop::flow`'s; this runs what it asks for and feeds the
//! answers back.

use std::rc::Rc;

use crate::guard::GuardedSpawn as _;
use bb_services::lease::Work;
use bb_workshop::files;
use bb_workshop::flow::{self, Effect, Event, PrepareFailure};
use bb_workshop::model::RemoteItem;
use bb_workshop::preflight::{ActionKind, Section};
use bb_workshop::prepare::prepare_upload;
use bb_workshop::steam::{Cancel, CreateResult, EResult, UpdateRequest, UploadProgress};
use bb_workshop::sync::{self, PullMessage};
use titanium::prelude::*;

use super::model::PublishModel;
use crate::workshop::SteamHandle;

impl PublishModel {
    /// Publish (or publish again after a failure). Going public asks once first.
    pub(super) fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flow.can_publish() || self.pulling {
            return;
        }
        let item = self.form_item_from(cx);
        let file_id = item.published_file_id();
        let remote = file_id.and_then(|id| self.known_remote.get(&id).copied());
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
        match self.lease.take(Work::Upload) {
            Ok(held) => self.held = Some(Rc::new(held)),
            Err(work) => {
                self.show_error(work.wait(), None);
                return cx.notify();
            }
        }
        self.flush_autosave(cx);
        let item = self.form_item_from(cx);
        let title = item.title.trim().to_owned();
        let name = if title.is_empty() { self.name.clone() } else { title };
        let pending_key = format!("{}|{}", self.project.key(), self.active_profile().id);
        self.error = None;
        self.cancel = Cancel::new();
        let effects = self.flow.update(Event::Publish { file_id: item.published_file_id(), pending_key, name });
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
        if !self.flow.is_uploading() {
            self.held = None;
        }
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
                // The changelog went up with this upload; the next one starts empty. A failed save is only logged.
                let input = self.changelog.clone();
                let window = self.window_handle();
                cx.defer(move |cx| {
                    window.update(cx, |_, window, cx| input.update(cx, |c, cx| c.set_value("", window, cx))).ok();
                });
                let entity = cx.entity();
                cx.defer(move |cx| entity.update(cx, |m, cx| m.save_draft(None, cx)));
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

    /// The new item's ID goes into the draft before the upload, so a failed upload's retry updates it; then the
    /// draft saves and `zone` is cleared of Blackbird's files.
    fn prepare(&mut self, file_id: u64, cx: &mut Context<Self>) {
        // The new item's ID goes into the draft before the upload: a failed upload's retry updates it.
        self.store_form(cx);
        self.profiles.profiles[self.active].item_mut().publisher_id = file_id.to_string();
        let zone = self.zone.clone();
        let (profiles, item) = (self.profiles.clone(), self.active_profile().item());
        let prepared = bb_services::writes::queue(move || prepare_upload(&zone, profiles, item));
        self.flow_task = Some(cx.spawn(async move |this, cx| {
            let prepared = prepared.done().await;
            this.update(cx, |m, cx| {
                let result = match prepared {
                    None => Err(PrepareFailure {
                        message: "Saving the draft stopped unexpectedly.".into(),
                        detail: String::new(),
                        retryable: true,
                    }),
                    Some(Ok(prepared)) => {
                        m.media_moved(&prepared.moved, cx);
                        m.media_folder = prepared.media_folder;
                        m.prepared = Some(prepared.item);
                        Ok(())
                    }
                    Some(Err(failure)) => Err(failure),
                };
                // The new item's ID may not be on disk yet: closing or quitting saves it.
                m.unsaved |= result.is_err();
                m.handle(Event::Prepared(result), cx);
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
        let Some(item) = self.prepared.take() else { return };
        let existing_image_indices =
            (self.opened_file_id == Some(file_id)).then(|| self.remote.as_ref().map(image_indices)).flatten();
        let request = UpdateRequest {
            file_id,
            title: item.title.clone(),
            description: item.description.clone(),
            thumbnail: item.thumbnail.clone(),
            content_folder: self.zone.clone(),
            tags: item.tag_list(),
            visibility: item.visibility(),
            change_note: item.changelog.clone(),
            preview_images: item.preview_image_list(),
            existing_image_indices,
        };
        let (sink, progress) = async_channel::unbounded::<UploadProgress>();
        let (held, bench) = (self.held.clone(), self.bench.clone());
        // detach: Steam can go on after the wait is stopped and the dialog closed. Builds stay out of the files until
        // it's finished with them, which is when the channel closes.
        cx.spawn(async move |this, cx| {
            while let Ok(p) = progress.recv().await {
                this.update(cx, |m, cx| m.handle(Event::Progress(p), cx)).ok();
            }
            drop(held);
            bench.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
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
                    m.known_remote.insert(file_id, visibility);
                }
                m.handle(Event::Uploaded(uploaded), cx);
            })
            .ok();
        }));
    }

    /// The sync check: Steam's copy of the item, compared with the draft as the dialog opened it. A row appears
    /// only when they differ; it never lands once a pull has replaced the draft or another version is showing.
    pub(super) fn start_sync_check(&mut self, cx: &mut Context<Self>) {
        let (Some(file_id), SteamHandle::Ready(steam)) = (self.opened_file_id, self.steam.clone()) else { return };
        if !steam.status().initialized {
            return;
        }
        self.show_status(sync::SYNC_STATUS);
        let opened_version = self.active;
        let local = self.opened_draft.clone();
        let cancel = self.cancel.clone();
        self.sync_task = Some(cx.spawn(async move |this, cx| {
            let remote = steam.current_item(file_id, cancel).recv().await.ok().flatten();
            let thumbnail = local.thumbnail.clone();
            let thumb_exists =
                cx.guarded_spawn(async move { bb_services::tools::is_file(std::path::Path::new(&thumbnail)) }).await;
            this.update(cx, |m, cx| {
                if m.draft_status == sync::SYNC_STATUS && m.error.is_none() {
                    m.draft_status.clear();
                }
                if m.pulling || m.active != opened_version {
                    return;
                }
                if let Some(remote) = &remote {
                    m.known_remote.insert(file_id, remote.metadata.visibility());
                    let mut row = sync::sync_row(&local, remote, thumb_exists);
                    if let Some(row) = row.as_mut() {
                        row.section = Some(Section::WorkshopSync);
                    }
                    bb_workshop::preflight::replace_section_check(&mut m.checks, Section::WorkshopSync, row);
                }
                m.remote = remote;
                m.checks_changed(cx);
            })
            .ok();
        }));
    }

    /// A preflight row's button.
    pub(super) fn check_action(&mut self, kind: ActionKind, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            ActionKind::OpenFolder(path) | ActionKind::OpenFile(path) => cx.open_with_system(&path),
            ActionKind::DismissInfo(title) => {
                self.checks.retain(|c| c.title != title);
                self.checks_changed(cx);
            }
            ActionKind::RetrySteam => self.retry_steam(cx),
            ActionKind::PullWorkshop => self.confirm_pull(window, cx),
            ActionKind::CleanXpaks => self.clean_xpaks(cx),
            // These run in the main window, so Publish closes first (one dialog at a time).
            ActionKind::SetupDoctor | ActionKind::BuildNow | ActionKind::ReadyForPublish => {
                let bench = self.bench.clone();
                titanium::overlay::close_dialog(window, cx);
                window.defer(cx, move |window, cx| {
                    bench
                        .update(cx, |b, cx| match kind {
                            ActionKind::SetupDoctor => b.run_command(crate::commands::Command::SetupDoctor, window, cx),
                            ActionKind::BuildNow => b.build(bb_core::build::BuildMode::Build, window, cx),
                            _ => b.prepare_for_publish(window, cx),
                        })
                        .ok();
                });
            }
        }
    }

    fn retry_steam(&mut self, cx: &mut Context<Self>) {
        let SteamHandle::Ready(steam) = self.steam.clone() else { return };
        self.show_status("Connecting to Steam…");
        self.sync_task = Some(cx.spawn(async move |this, cx| {
            let ok = steam.initialize().recv().await.unwrap_or(false);
            let detail = steam.status().detail;
            this.update(cx, |m, cx| {
                if ok {
                    m.checks.retain(|c| c.title != "Steam");
                    m.show_status("Connected to Steam");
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
        self.sync_task = Some(cx.spawn(async move |this, cx| {
            let cleaned = cx
                .guarded_spawn(async move {
                    let _held = held;
                    bb_fsops::clean_xpaks(&folder, &bb_fsops::ShellRecycleBin)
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
        if self.pulling || self.flow.is_uploading() {
            return;
        }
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
                move |window, cx| {
                    this.update(cx, |m, cx| m.pull(window, cx));
                },
            );
        });
    }

    fn pull(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let (Some(file_id), SteamHandle::Ready(steam)) =
            (self.form_item_from(cx).published_file_id(), self.steam.clone())
        else {
            return;
        };
        self.pulling = true;
        self.show_status(sync::PULLING_STATUS);
        self.checks_changed(cx);
        let target = self.active;
        let local = self.form_item_from(cx);
        let media_folder = files::media_folder(&self.zone);
        let cancel = self.cancel.clone();
        self.sync_task = Some(cx.spawn(async move |this, cx| {
            let remote: Option<RemoteItem> = steam.current_item(file_id, cancel).recv().await.ok().flatten();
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
            this.update(cx, |m, cx| m.pulled(target, local, pulled, cx)).ok();
        }));
        cx.notify();
    }

    fn pulled(
        &mut self,
        target: usize,
        mut draft: bb_workshop::model::WorkshopItem,
        pulled: Option<(RemoteItem, sync::PulledMedia)>,
        cx: &mut Context<Self>,
    ) {
        self.pulling = false;
        if self.active != target {
            if self.draft_status == sync::PULLING_STATUS {
                self.draft_status.clear();
            }
            return self.checks_changed(cx);
        }
        let Some((remote, media)) = pulled else {
            self.show_error(sync::PULL_READ_FAILED, None);
            return self.checks_changed(cx);
        };
        if let Some(id) = draft.published_file_id() {
            self.known_remote.insert(id, remote.metadata.visibility());
        }
        sync::apply_pulled(&mut draft, &remote.metadata, &media);
        *self.profiles.profiles[self.active].item_mut() = draft;
        self.checks.retain(|c| c.title != sync::SYNC_CHECK_TITLE);
        let window = self.window_handle();
        let entity = cx.entity();
        let message = sync::pull_message(&media);
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    entity.update(cx, |m, cx| {
                        m.load_form(window, cx);
                        m.refresh_checks(cx);
                        m.save_draft(None, cx);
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

fn image_indices(remote: &RemoteItem) -> Vec<u32> {
    remote.additional_previews.iter().filter(|p| p.is_image()).map(|p| p.index).collect()
}
