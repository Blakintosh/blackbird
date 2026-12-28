//! The Publish dialog's state (C# `PublishDialogViewModel`): the form over the active Workshop version, the
//! preflight rows, the versions, and the draft autosave. The publish flow itself is `bb_workshop::flow`, driven
//! from `run.rs`.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;
use std::time::Duration;

use bb_services::lease::{Held, ToolsLease, Work};
use bb_services::writes;
use bb_workshop::bbcode::{self, PreviewLine};
use bb_workshop::files::{DraftFiles, MovedMedia, Saved};
use bb_workshop::flow::{Event, PrepareFailure, PublishFlow};
use bb_workshop::form::{self, WORKSHOP_TAGS};
use bb_workshop::model::{Profile, Profiles, Visibility, WorkshopItem};
use bb_workshop::preflight::{self, Check, Section};
use bb_workshop::prepare::Upload;
use bb_workshop::saves::{DraftSaves, OnDisk};
use bb_workshop::steam::Cancel;
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

use super::checks::{ProjectLook, merge};
use crate::workbench::Workbench;
use crate::workshop::SteamHandle;

/// Everything the dialog opens with, read off the UI thread.
pub struct Opened {
    pub project: Project,
    pub name: String,
    pub files: DraftFiles,
    pub profiles: Profiles,
    pub checks: Vec<Check>,
    pub media_folder: Option<PathBuf>,
}

/// What Steam has for the version that's showing.
pub(super) struct SteamItem {
    pub(super) file_id: u64,
    /// Once Steam has said, so updating a public item doesn't ask again.
    pub(super) visibility: Option<Visibility>,
    /// The sync check or the pull. It goes with the item: an answer never reaches another version.
    pub(super) query: Option<Task<()>>,
}

/// A project's Workshop draft, and the upload that may have its files. There's one per project, and the app keeps it
/// until it's closed with nothing outstanding (`PublishSlot::drafts`).
pub struct PublishModel {
    pub(super) bench: WeakEntity<Workbench>,
    pub(super) lease: ToolsLease,
    /// The draft on disk.
    pub(super) files: DraftFiles,
    /// When the draft may be written there. An upload's hold on the project's files is in here.
    pub(super) saves: DraftSaves<Held>,
    /// The dialog showing this draft.
    pub(super) dialog: Option<titanium::overlay::DialogId>,
    /// The upload as it was confirmed.
    pub(super) upload: Option<Upload>,
    /// Steam has the project's files until this ends, however the upload was left.
    pub(super) steam_files: Option<Task<()>>,
    /// The other work that had the files when it was last looked at.
    busy: Option<Work>,
    pub(super) recheck: Option<Task<()>>,
    window: titanium::actions::gpui::AnyWindowHandle,
    pub(super) steam: SteamHandle,
    pub(super) project: Project,
    pub(super) name: String,
    pub(super) profiles: Profiles,
    pub(super) active: usize,
    pub(super) title: Entity<TextInput>,
    pub(super) description: Entity<TextAreaState>,
    pub(super) changelog: Entity<TextAreaState>,
    pub(super) thumbnail: Entity<TextInput>,
    pub(super) visibility: Visibility,
    pub(super) tags: [bool; WORKSHOP_TAGS.len()],
    pub(super) gallery: Vec<String>,
    pub(super) gallery_selected: Option<usize>,
    pub(super) checks: Vec<Check>,
    pub(super) banner_expanded: bool,
    pub(super) flow: PublishFlow,
    /// Stops waiting for the upload.
    pub(super) cancel: Cancel,
    /// The neutral footer line ("Unsaved changes", "Draft autosaved 3:41 PM").
    pub(super) draft_status: String,
    /// The footer error and its detail (the tooltip).
    pub(super) error: Option<(String, Option<String>)>,
    pub(super) preview: Option<Vec<PreviewLine>>,
    pub(super) media_folder: Option<PathBuf>,
    /// Replaced by [`Self::ask_steam`] whenever another draft is in the form.
    pub(super) steam_item: Option<SteamItem>,
    pub(super) pulling: bool,
    /// The description's key scope, for Ctrl+B, Ctrl+I and Ctrl+U.
    pub(super) bbcode_focus: titanium::actions::FocusHandle,
    /// A file picker that's open (Browse…, Add…).
    pub(super) picker: Option<Task<()>>,
    autosave: Option<Task<()>>,
    preview_debounce: Option<Task<()>>,
    media_check: Option<Task<()>>,
    save: Option<Task<()>>,
    pub(super) flow_task: Option<Task<()>>,
    /// A preflight row's fix.
    pub(super) fix_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PublishModel {
    pub fn new(
        opened: Opened,
        steam: SteamHandle,
        (bench, lease): (Entity<Workbench>, ToolsLease),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Opened { project, name, files, mut profiles, checks, media_folder } = opened;
        let active = active_index(&mut profiles);
        let title = cx.new(|cx| text_input("", window, cx));
        let thumbnail = cx.new(|cx| text_input("Image path", window, cx));
        let description = cx.new(|cx| text_area("", window, cx));
        let changelog = cx.new(|cx| text_area("What changed in this upload", window, cx));
        let subscriptions = vec![
            cx.subscribe(&title, |this, _, e: &TextInputEvent, cx| this.edited(e, Edited::Text, cx)),
            cx.subscribe(&thumbnail, |this, _, e: &TextInputEvent, cx| this.edited(e, Edited::Thumbnail, cx)),
            cx.subscribe(&description, |this, _, e: &TextInputEvent, cx| this.edited(e, Edited::Description, cx)),
            cx.subscribe(&changelog, |this, _, e: &TextInputEvent, cx| this.edited(e, Edited::Text, cx)),
            cx.observe(&bench, |this, _, cx| this.follow_lease(cx)),
            // Quitting: the last edit is on disk before the app goes.
            cx.on_app_quit(|this, cx| {
                this.save_changes(cx);
                writes::drain(Duration::from_secs(2));
                async {}
            }),
        ];
        let mut this = PublishModel {
            bench: bench.downgrade(),
            busy: lease.current(),
            lease,
            files,
            saves: DraftSaves::default(),
            dialog: None,
            upload: None,
            steam_files: None,
            recheck: None,
            window: window.window_handle(),
            steam,
            project,
            name,
            profiles,
            active,
            title,
            description,
            changelog,
            thumbnail,
            visibility: Visibility::Private,
            tags: [false; WORKSHOP_TAGS.len()],
            gallery: Vec::new(),
            gallery_selected: None,
            checks,
            banner_expanded: false,
            flow: PublishFlow::new(),
            cancel: Cancel::new(),
            draft_status: String::new(),
            error: None,
            preview: None,
            media_folder,
            steam_item: None,
            pulling: false,
            bbcode_focus: cx.focus_handle(),
            picker: None,
            autosave: None,
            preview_debounce: None,
            media_check: None,
            save: None,
            flow_task: None,
            fix_task: None,
            _subscriptions: subscriptions,
        };
        this.load_form(window, cx);
        this.refresh_checks(cx);
        this.title.update(cx, |t, cx| t.focus(window, cx));
        this
    }

    /// Why the draft can't be changed now: what's on screen is what's going up, or about to be replaced.
    pub(super) fn locked(&self) -> Option<&'static str> {
        if self.flow.is_uploading() {
            Some(Work::Upload.wait())
        } else if self.pulling {
            Some("Wait for the pull from Workshop to finish.")
        } else {
            None
        }
    }

    /// Everything the user can change goes through here, wherever it came from.
    pub(super) fn edit(&mut self, change: impl FnOnce(&mut Self)) {
        if self.locked().is_none() {
            change(self);
        }
    }

    pub(super) fn window_handle(&self) -> titanium::actions::gpui::AnyWindowHandle {
        self.window
    }

    /// The dialog closed. The draft goes too, unless something of it is outstanding.
    pub(super) fn closed(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        if self.saves.state() == OnDisk::Waiting {
            let text = format!("{}'s Workshop draft saves when Steam finishes with the upload.", self.name);
            self.bench.update(cx, |b, cx| b.set_status(&text, cx)).ok();
        }
        self.forget_if_done(cx);
    }

    fn forget_if_done(&self, cx: &mut Context<Self>) {
        if self.dialog.is_none() && !self.saves.outstanding() {
            let this = cx.entity_id();
            super::slot(cx).drafts.retain(|d| d.entity_id() != this);
        }
    }

    pub(super) fn type_label(&self) -> &'static str {
        match self.project.kind {
            ProjectKind::Map => "Map",
            ProjectKind::Mod => "Mod",
        }
    }

    pub(super) fn active_profile(&self) -> &Profile {
        &self.profiles.profiles[self.active.min(self.profiles.profiles.len().saturating_sub(1))]
    }

    /// Puts the active version's item into the form, without counting it as an edit.
    pub(super) fn load_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut item = self.active_profile().item();
        item.ensure_identity(self.project.kind, &self.project.name);
        self.title.update(cx, |t, cx| t.set_value(item.title.clone(), window, cx));
        self.description.update(cx, |t, cx| t.set_value(item.description.clone(), window, cx));
        self.changelog.update(cx, |t, cx| t.set_value(item.changelog.clone(), window, cx));
        self.thumbnail.update(cx, |t, cx| t.set_value(item.thumbnail.clone(), window, cx));
        self.visibility = item.visibility();
        let selected = item.tag_list();
        self.tags = std::array::from_fn(|i| selected.iter().any(|t| t.eq_ignore_ascii_case(WORKSHOP_TAGS[i])));
        self.gallery = item.preview_image_list();
        self.gallery_selected = None;
        self.preview = bbcode::preview(&item.description);
    }

    /// Shows the version that's active now. What's known of the last one's Steam item, and how its upload went, go.
    fn show_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flow.update(Event::Edited);
        self.error = None;
        self.load_form(window, cx);
        self.refresh_checks(cx);
        self.ask_steam(cx);
    }

    /// Stores the form into the active version.
    pub(super) fn store_form(&mut self, cx: &App) {
        let item = self.form_item_from(cx);
        *self.profiles.profiles[self.active].item_mut() = item;
    }

    /// The active version's item as the form shows it now.
    pub(super) fn form_item_from(&self, cx: &App) -> WorkshopItem {
        let profile = &self.profiles.profiles[self.active];
        let mut item = WorkshopItem {
            publisher_id: profile.item().publisher_id,
            title: self.title.read(cx).value().to_string(),
            description: self.description.read(cx).value().to_string(),
            thumbnail: self.thumbnail.read(cx).value().to_string(),
            changelog: self.changelog.read(cx).value().to_string(),
            ..WorkshopItem::default()
        };
        item.ensure_identity(self.project.kind, &self.project.name);
        let tags: Vec<&str> = WORKSHOP_TAGS.iter().zip(self.tags).filter(|(_, on)| *on).map(|(t, _)| *t).collect();
        item.set_tag_list(&tags);
        item.set_visibility(self.visibility);
        item.set_preview_image_list(&self.gallery);
        item
    }

    fn edited(&mut self, event: &TextInputEvent, what: Edited, cx: &mut Context<Self>) {
        if !matches!(event, TextInputEvent::Change) {
            return;
        }
        match what {
            Edited::Description => self.schedule_preview(cx),
            Edited::Thumbnail => self.schedule_media_check(cx),
            Edited::Text => {}
        }
        self.refresh_text_checks(cx);
        self.queue_autosave(cx);
    }

    /// The preview rebuilds once typing pauses; clearing the field applies at once.
    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        let text = self.description.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.preview = None;
            self.preview_debounce = None;
            return;
        }
        self.preview_debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let lines = cx.guarded_spawn(async move { bbcode::preview(&text) }).await;
            this.update(cx, |this, cx| {
                this.preview = lines;
                cx.notify();
            })
            .ok();
        }));
    }

    /// The thumbnail and gallery rows touch the disk, so they're checked off the UI thread after a pause.
    pub(super) fn schedule_media_check(&mut self, cx: &mut Context<Self>) {
        self.media_check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let Ok((thumbnail, gallery)) = this.read_with(cx, |this, cx| this.images(cx)) else { return };
            let rows = cx.guarded_spawn(async move { media_rows(&thumbnail, &gallery) }).await;
            this.update(cx, |this, cx| {
                this.show_media_rows(rows);
                this.checks_changed(cx);
            })
            .ok();
        }));
    }

    /// The thumbnail's path and the gallery's, as the form has them now.
    fn images(&self, cx: &App) -> (String, Vec<String>) {
        (self.thumbnail.read(cx).value().to_string(), self.gallery.clone())
    }

    fn show_media_rows(&mut self, (thumbnail, gallery): MediaRows) {
        preflight::replace_section_check(&mut self.checks, Section::Thumbnail, thumbnail);
        preflight::replace_section_check(&mut self.checks, Section::Gallery, gallery);
    }

    pub(super) fn refresh_text_checks(&mut self, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().to_string();
        let description = self.description.read(cx).value().to_string();
        let changelog = self.changelog.read(cx).value().to_string();
        preflight::replace_section_check(&mut self.checks, Section::Title, preflight::title_check(&title));
        preflight::replace_section_check(
            &mut self.checks,
            Section::Description,
            preflight::description_check(&description),
        );
        preflight::replace_section_check(&mut self.checks, Section::Changelog, preflight::changelog_check(&changelog));
        self.checks_changed(cx);
    }

    pub(super) fn refresh_checks(&mut self, cx: &mut Context<Self>) {
        self.refresh_text_checks(cx);
        self.schedule_media_check(cx);
    }

    pub(super) fn checks_changed(&mut self, cx: &mut Context<Self>) {
        let blockers = self.blockers();
        let busy = self.busy.map(Work::wait);
        self.flow.update(Event::ChecksChanged { blockers, busy, pulling: self.pulling });
        cx.notify();
    }

    pub(super) fn blockers(&self) -> usize {
        form::banner(&self.checks).blockers
    }

    /// Other work with the project's files started or ended: publishing waits for it, and what it left is looked at.
    fn follow_lease(&mut self, cx: &mut Context<Self>) {
        let busy = self.lease.current().filter(|_| !self.flow.is_uploading());
        if busy == self.busy {
            return;
        }
        self.busy = busy;
        self.checks_changed(cx);
        if busy.is_none() && !self.flow.is_uploading() {
            self.look_again(|_, _, _| (), cx);
        }
    }

    /// Reads the project's rows again, then calls `done` with whether that worked.
    pub(super) fn look_again(
        &mut self,
        done: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(bench) = self.bench.upgrade() else { return };
        let look = ProjectLook::new(bench.read(cx), self.project.clone(), cx);
        let steam = match &self.steam {
            SteamHandle::Ready(steam) => (steam.status().initialized, steam.status().detail),
            SteamHandle::Unavailable(reason) => (false, reason.clone()),
        };
        // An image can go from the disk without the form changing.
        let images = self.images(cx);
        let checks = cx.guarded_try(writes::after_saves(move || {
            let rows = media_rows(&images.0, &images.1);
            (look.checks(steam), images, rows)
        }));
        self.recheck = Some(cx.spawn(async move |this, cx| {
            let fresh = checks.await;
            this.update(cx, |this, cx| {
                let looked = fresh.is_some();
                if let Some((fresh, images, rows)) = fresh {
                    this.checks = merge(fresh, &this.checks);
                    // Images chosen since then have their own check on its way.
                    if images == this.images(cx) {
                        this.show_media_rows(rows);
                    }
                    this.checks_changed(cx);
                }
                done(this, looked, cx);
            })
            .ok();
        }));
    }

    /// An edit: the footer says so, and the draft saves once edits pause for 700 ms.
    pub(super) fn queue_autosave(&mut self, cx: &mut Context<Self>) {
        // Editing moves on from however the last upload or save went.
        self.flow.update(Event::Edited);
        self.error = None;
        self.draft_status = form::UNSAVED.into();
        self.saves.changed();
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            this.update(cx, |this, cx| this.save_changes(cx)).ok();
        }));
        cx.notify();
    }

    /// A change that saves straight away.
    pub(super) fn save_now(&mut self, cx: &mut Context<Self>) {
        self.saves.changed();
        self.save_changes(cx);
    }

    /// Writes what isn't on disk yet, or leaves it for the write or the upload that's in the way.
    pub(super) fn save_changes(&mut self, cx: &mut Context<Self>) {
        self.write_changes(None, cx);
    }

    /// The upload has ended and Steam is finished with the files: the changes that waited go to disk, and then builds,
    /// installs and renames get the files back.
    pub(super) fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.flow.is_uploading() || self.steam_files.is_some() {
            return;
        }
        if let Some(held) = self.saves.release() {
            self.write_changes(Some(held), cx);
            if self.steam_item.is_none() && self.dialog.is_some() {
                self.ask_steam(cx);
            }
            self.forget_if_done(cx);
        }
    }

    /// Queues the versions file and `workshop.json` as they are now. `held` keeps other work off them until it lands.
    fn write_changes(&mut self, held: Option<Held>, cx: &mut Context<Self>) {
        if !self.saves.begin() {
            if self.draft_status == form::UNSAVED && self.saves.is_held() {
                self.draft_status = form::SAVES_AFTER_UPLOAD.into();
                cx.notify();
            }
            return;
        }
        self.store_form(cx);
        self.autosave = None;
        let files = self.files.clone();
        let (mut profiles, mut active) = (self.profiles.clone(), self.active_profile().item());
        let saved = writes::queue(move || files.save(&mut profiles, &mut active));
        self.save = Some(cx.spawn(async move |this, cx| {
            let saved = match saved.done().await {
                Some(saved) => saved.map_err(|e| PrepareFailure::from(&e)),
                None => Err(PrepareFailure {
                    message: "Saving it stopped unexpectedly.".into(),
                    detail: String::new(),
                    changed_outside: false,
                }),
            };
            drop(held);
            this.update(cx, |this, cx| {
                this.saved(saved, cx);
                this.bench.update(cx, |_, cx| cx.notify()).ok();
            })
            .ok();
        }));
    }

    fn saved(&mut self, saved: Result<Saved, PrepareFailure>, cx: &mut Context<Self>) {
        match saved {
            Ok(saved) => {
                self.media_moved(&saved.moved, cx);
                self.media_folder = saved.media_folder;
                if [form::UNSAVED, form::SAVES_AFTER_UPLOAD].contains(&self.draft_status.as_str()) {
                    self.draft_status = format!("Draft autosaved {}", bb_services::tools::local_short_time());
                }
                self.landed(Ok(()), cx);
                // A change made meanwhile, once the form has the images' new paths.
                let this = cx.entity();
                cx.defer(move |cx| this.update(cx, |this, cx| this.save_changes(cx)));
            }
            Err(failure) => {
                if self.dialog.is_some() {
                    let text = format!("Couldn't save the Workshop draft. {}", failure.message);
                    self.show_error(text, Some(failure.detail.clone()));
                } else {
                    let text = format!("Couldn't save {}'s Workshop draft. {}", self.name, failure.message);
                    self.bench.update(cx, |b, cx| b.set_status(&text, cx)).ok();
                }
                self.landed(Err(failure), cx);
            }
        }
        self.forget_if_done(cx);
    }

    /// Records how a write ended; one that met somebody else's change asks whose to keep.
    pub(super) fn landed(&mut self, result: Result<(), PrepareFailure>, cx: &mut Context<Self>) {
        let changed_outside = result.as_ref().is_err_and(|failure| failure.changed_outside);
        let row = changed_outside.then(preflight::changed_outside_check);
        preflight::replace_section_check(&mut self.checks, Section::Draft, row);
        self.saves.landed(result);
        self.checks_changed(cx);
    }

    /// "Keep my changes": the draft replaces what somebody else saved.
    pub(super) fn keep_changes(&mut self, cx: &mut Context<Self>) {
        let files = self.files.clone();
        writes::queue(move || files.allow_replacing());
        self.show_status(form::UNSAVED);
        self.save_now(cx);
    }

    /// Closing or quitting without the last changes.
    pub(super) fn discard_changes(&mut self, _: &mut Context<Self>) {
        self.autosave = None;
        self.save = None;
        self.saves.discard();
    }

    /// "Load from disk": what somebody else saved replaces the draft.
    pub(super) fn load_from_disk(&mut self, cx: &mut Context<Self>) {
        let zone = self.files.zone().to_owned();
        let read = cx.guarded_spawn(writes::after_saves(move || DraftFiles::open(&zone)));
        let window = self.window;
        self.fix_task = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            cx.update_window(window, |_, window, cx| {
                this.update(cx, |this, cx| match read {
                    // Publishing began meanwhile: what's on screen is going up.
                    _ if this.locked().is_some() => {}
                    Ok((files, mut profiles)) => {
                        this.discard_changes(cx);
                        this.active = active_index(&mut profiles);
                        (this.files, this.profiles) = (files, profiles);
                        this.landed(Ok(()), cx);
                        this.show_version(window, cx);
                        this.show_status("Loaded the saved draft");
                    }
                    Err(error) => {
                        this.show_error(format!("Couldn't load the saved draft. {error}"), Some(error.detail()));
                        cx.notify();
                    }
                })
                .ok();
            })
            .ok();
        }));
    }

    /// Points every version's thumbnail and gallery, the upload and the form at media a save moved out of `zone`.
    pub(super) fn media_moved(&mut self, moved: &MovedMedia, cx: &mut Context<Self>) {
        for profile in &mut self.profiles.profiles {
            moved.follow_item(profile.item_mut());
        }
        if let Some(upload) = &mut self.upload {
            moved.follow_item(&mut upload.item);
        }
        let (thumbnail, gallery) = self.images(cx);
        let new_thumbnail = moved.follow(&thumbnail);
        let new_gallery: Vec<String> = gallery.iter().map(|g| moved.follow(g)).collect();
        if new_thumbnail == thumbnail && new_gallery == gallery {
            return;
        }
        self.gallery = new_gallery;
        if new_thumbnail != thumbnail {
            self.thumbnail_set(new_thumbnail, cx);
        }
        self.schedule_media_check(cx);
    }

    fn thumbnail_set(&mut self, value: String, cx: &mut Context<Self>) {
        let window = self.window;
        let input = self.thumbnail.clone();
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| input.update(cx, |t, cx| t.set_value(value, window, cx))).ok();
        });
    }

    pub(super) fn show_error(&mut self, message: impl Into<String>, detail: Option<String>) {
        self.error = Some((message.into(), detail.filter(|d| !d.trim().is_empty())));
    }

    /// A neutral footer line; replaces any error.
    pub(super) fn show_status(&mut self, message: impl Into<String>) {
        self.error = None;
        self.draft_status = message.into();
    }

    // ── Form edits that aren't text ──

    pub(super) fn set_visibility(&mut self, visibility: Visibility, cx: &mut Context<Self>) {
        self.visibility = visibility;
        self.queue_autosave(cx);
    }

    pub(super) fn toggle_tag(&mut self, index: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(tag) = self.tags.get_mut(index) {
            *tag = on;
            self.queue_autosave(cx);
        }
    }

    pub(super) fn add_gallery(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            let path = path.display().to_string();
            if !self.gallery.iter().any(|g| g.eq_ignore_ascii_case(&path)) {
                self.gallery.push(path);
            }
        }
        self.schedule_media_check(cx);
        self.queue_autosave(cx);
    }

    pub(super) fn remove_gallery(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.gallery_selected.take().filter(|&i| i < self.gallery.len()) {
            self.gallery.remove(i);
            self.schedule_media_check(cx);
            self.queue_autosave(cx);
        }
    }

    pub(super) fn set_thumbnail(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.thumbnail.update(cx, |t, cx| t.set_value(path.display().to_string(), window, cx));
        self.schedule_media_check(cx);
        self.queue_autosave(cx);
    }

    pub(super) fn format_description(&mut self, format: bbcode::Format, window: &mut Window, cx: &mut Context<Self>) {
        let (text, range) = {
            let d = self.description.read(cx);
            (d.value().to_string(), d.selected_range())
        };
        let edit = bbcode::apply(format, &text, range.start, range.end);
        self.description.update(cx, |d, cx| {
            d.set_value(edit.text.clone(), window, cx);
            d.set_selected_range(edit.selection_start..edit.selection_end, cx);
            d.focus(window, cx);
        });
        self.schedule_preview(cx);
        self.refresh_text_checks(cx);
        self.queue_autosave(cx);
    }

    // ── Workshop versions ──

    /// Switching only changes what the form shows; the choice reaches the disk with the next edit.
    pub(super) fn select_version(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.active || index >= self.profiles.profiles.len() {
            return;
        }
        self.store_form(cx);
        self.active = index;
        self.profiles.active_profile_id = self.profiles.profiles[index].id.clone();
        self.show_version(window, cx);
        cx.notify();
    }

    fn add_version(&mut self, name: &str, item: WorkshopItem, window: &mut Window, cx: &mut Context<Self>) {
        self.store_form(cx);
        let id = self.profiles.unique_profile_id(name);
        self.profiles.profiles.push(Profile {
            id: id.clone(),
            name: name.trim().to_owned(),
            workshop_json: Some(item),
        });
        self.active = self.profiles.profiles.len() - 1;
        self.profiles.active_profile_id = id;
        self.show_version(window, cx);
        self.save_now(cx);
    }

    /// New version…: a separate Workshop item, starting from a blank page.
    pub(super) fn create_version(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut item = WorkshopItem { title: self.name.clone(), ..WorkshopItem::default() };
        item.ensure_identity(self.project.kind, &self.project.name);
        item.set_visibility(Visibility::Private);
        self.add_version(name, item, window, cx);
    }

    /// Duplicate…: a separate Workshop item that starts with this version's details.
    pub(super) fn duplicate_version(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut item = self.form_item_from(cx);
        item.publisher_id.clear();
        item.changelog.clear();
        item.set_visibility(Visibility::Private);
        self.add_version(name, item, window, cx);
    }

    pub(super) fn rename_version(&mut self, name: &str, cx: &mut Context<Self>) {
        self.profiles.profiles[self.active].name = name.trim().to_owned();
        self.save_now(cx);
        cx.notify();
    }

    pub(super) fn delete_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles.profiles.len() <= 1 {
            return;
        }
        self.profiles.profiles.remove(self.active);
        self.active = 0;
        self.profiles.active_profile_id = self.profiles.profiles[0].id.clone();
        self.show_version(window, cx);
        self.save_now(cx);
        cx.notify();
    }
}

/// Which version is showing, once the list is in order.
fn active_index(profiles: &mut Profiles) -> usize {
    profiles.normalize(None);
    profiles.profiles.iter().position(|p| p.id.eq_ignore_ascii_case(&profiles.active_profile_id)).unwrap_or(0)
}

#[derive(Clone, Copy)]
enum Edited {
    Text,
    Description,
    Thumbnail,
}

type MediaRows = (Option<Check>, Option<Check>);

/// The thumbnail and gallery rows. Blocks on the disk.
fn media_rows(thumbnail: &str, gallery: &[String]) -> MediaRows {
    let probe = preflight::FsProbe;
    (preflight::thumbnail_check(thumbnail, &probe), preflight::gallery_check(gallery, &probe))
}
