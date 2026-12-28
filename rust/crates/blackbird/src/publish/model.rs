//! The Publish dialog's state (C# `PublishDialogViewModel`): the form over the active Workshop version, the
//! preflight rows, the versions, and the draft autosave. The publish flow itself is `bb_workshop::flow`, driven
//! from `run.rs`.

use crate::guard::GuardedSpawn as _;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use bb_services::lease::{Held, ToolsLease, Work};
use bb_services::writes::{self, Queued};
use bb_workshop::bbcode::{self, PreviewLine};
use bb_workshop::files::{self, MovedMedia};
use bb_workshop::flow::{Event, PublishFlow};
use bb_workshop::form::{self, WORKSHOP_TAGS};
use bb_workshop::model::{Profile, Profiles, RemoteItem, Visibility, WorkshopItem};
use bb_workshop::preflight::{self, Check, Section};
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
    pub profiles: Profiles,
    pub checks: Vec<Check>,
    pub media_folder: Option<PathBuf>,
}

pub struct PublishModel {
    pub(super) bench: WeakEntity<Workbench>,
    pub(super) lease: ToolsLease,
    /// The project's files are this upload's until it ends.
    pub(super) held: Option<Held>,
    /// The other work that had the files when it was last looked at.
    busy: Option<Work>,
    pub(super) recheck: Option<Task<()>>,
    window: titanium::actions::gpui::AnyWindowHandle,
    pub(super) steam: SteamHandle,
    pub(super) project: Project,
    pub(super) name: String,
    pub(super) zone: PathBuf,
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
    pub(super) cancel: Cancel,
    /// The neutral footer line ("Unsaved changes", "Draft autosaved 3:41 PM").
    pub(super) draft_status: String,
    /// The footer error and its detail (the tooltip).
    pub(super) error: Option<(String, Option<String>)>,
    pub(super) preview: Option<Vec<PreviewLine>>,
    pub(super) media_folder: Option<PathBuf>,
    /// What Steam last showed for each item's visibility, so updating a public item doesn't ask again.
    pub(super) known_remote: HashMap<u64, Visibility>,
    /// The item as Steam had it when the dialog opened (the sync check), and its ID.
    pub(super) remote: Option<RemoteItem>,
    pub(super) opened_file_id: Option<u64>,
    pub(super) pulling: bool,
    /// The draft as the dialog opened it: the sync check compares against this.
    pub(super) opened_draft: WorkshopItem,
    /// The description's key scope, for Ctrl+B, Ctrl+I and Ctrl+U.
    pub(super) bbcode_focus: titanium::actions::FocusHandle,
    /// A file picker that's open (Browse…, Add…).
    pub(super) picker: Option<Task<()>>,
    pending_autosave: bool,
    is_closed: bool,
    autosave: Option<Task<()>>,
    preview_debounce: Option<Task<()>>,
    media_check: Option<Task<()>>,
    pub(super) save: Option<Task<()>>,
    pub(super) flow_task: Option<Task<()>>,
    pub(super) progress_task: Option<Task<()>>,
    pub(super) sync_task: Option<Task<()>>,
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
        let Opened { project, name, mut profiles, checks, media_folder } = opened;
        profiles.normalize(None);
        let active =
            profiles.profiles.iter().position(|p| p.id.eq_ignore_ascii_case(&profiles.active_profile_id)).unwrap_or(0);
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
                this.flush_autosave(cx);
                writes::drain(Duration::from_secs(2));
                async {}
            }),
        ];
        let zone = project.path.join("zone");
        let mut this = PublishModel {
            bench: bench.downgrade(),
            busy: lease.current(),
            lease,
            held: None,
            recheck: None,
            window: window.window_handle(),
            steam,
            project,
            name,
            zone,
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
            known_remote: HashMap::new(),
            remote: None,
            opened_file_id: None,
            pulling: false,
            opened_draft: WorkshopItem::default(),
            bbcode_focus: cx.focus_handle(),
            picker: None,
            pending_autosave: false,
            is_closed: false,
            autosave: None,
            preview_debounce: None,
            media_check: None,
            save: None,
            flow_task: None,
            progress_task: None,
            sync_task: None,
            _subscriptions: subscriptions,
        };
        this.load_form(window, cx);
        this.opened_draft = this.form_item_from(cx);
        this.opened_file_id = this.opened_draft.published_file_id();
        this.refresh_checks(cx);
        this.title.update(cx, |t, cx| t.focus(window, cx));
        this
    }

    pub(super) fn window_handle(&self) -> titanium::actions::gpui::AnyWindowHandle {
        self.window
    }

    /// Cancel or Esc: during an upload it asks first, and the dialog stays open either way.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.flow.is_uploading() {
            return true;
        }
        let model = cx.entity();
        window.defer(cx, move |window, cx| confirm_stop(model, false, window, cx));
        false
    }

    /// The dialog closed: an edit still waiting is saved now, even though this model is about to go, and a save that
    /// is still on its way keeps its reporter.
    pub(super) fn closed(&mut self, cx: &mut Context<Self>) {
        self.flush_autosave(cx);
        self.is_closed = true;
        if let Some(save) = self.save.take() {
            // detach: only a failure is left to report, in the main window.
            save.detach();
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
        let thumbnail = self.thumbnail.read(cx).value().to_string();
        let gallery = self.gallery.clone();
        self.media_check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let probe = preflight::FsProbe;
            let rows = cx
                .guarded_spawn(async move {
                    (preflight::thumbnail_check(&thumbnail, &probe), preflight::gallery_check(&gallery, &probe))
                })
                .await;
            this.update(cx, |this, cx| {
                preflight::replace_section_check(&mut this.checks, Section::Thumbnail, rows.0);
                preflight::replace_section_check(&mut this.checks, Section::Gallery, rows.1);
                this.checks_changed(cx);
            })
            .ok();
        }));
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
        let busy = self.lease.current().filter(|_| self.held.is_none());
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
        let checks = cx.guarded_try(writes::after_saves(move || look.checks(steam)));
        self.recheck = Some(cx.spawn(async move |this, cx| {
            let fresh = checks.await;
            this.update(cx, |this, cx| {
                let looked = fresh.is_some();
                if let Some(fresh) = fresh {
                    this.checks = merge(fresh, &this.checks);
                    this.checks_changed(cx);
                }
                done(this, looked, cx);
            })
            .ok();
        }));
    }

    /// An edit: the footer says so, and the draft saves once edits pause for 700 ms.
    pub(super) fn queue_autosave(&mut self, cx: &mut Context<Self>) {
        // Editing moves on from whatever went wrong last.
        self.error = None;
        self.draft_status = form::UNSAVED.into();
        self.pending_autosave = true;
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            this.update(cx, |this, cx| this.flush_autosave(cx)).ok();
        }));
        cx.notify();
    }

    /// Saves now if an edit is waiting (closing the dialog never drops one).
    pub(super) fn flush_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.pending_autosave {
            return;
        }
        self.pending_autosave = false;
        self.autosave = None;
        let time = bb_services::tools::local_short_time();
        self.save_draft(Some(format!("Draft autosaved {time}")), cx);
    }

    /// Queues the versions file and `workshop.json` as they are now; saves land in the order they're made, even
    /// after the dialog closes.
    fn queue_save(&self, cx: &App) -> Queued<Result<files::SaveOutcome, files::WorkshopFileError>> {
        let zone = self.zone.clone();
        let mut profiles = self.profiles.clone();
        let mut active = self.form_item_from(cx);
        writes::queue(move || files::save_workshop_files(&zone, &mut profiles, &mut active))
    }

    /// Writes the versions file and `workshop.json` off the UI thread, one save after another. `done` is the
    /// footer line once it lands.
    pub(super) fn save_draft(&mut self, done: Option<String>, cx: &mut Context<Self>) {
        self.store_form(cx);
        let saved = self.queue_save(cx);
        let previous = self.save.take();
        let (bench, name) = (self.bench.clone(), self.name.clone());
        self.save = Some(cx.spawn(async move |this, cx| {
            // The one before still has moved media or an error to hand over.
            if let Some(previous) = previous {
                previous.await;
            }
            let Some(saved) = saved.done().await else { return };
            // With the dialog closed, a save that failed says so in the main window.
            let is_open = this.read_with(cx, |this, _| !this.is_closed).unwrap_or(false);
            if let (false, Err(e)) = (is_open, &saved) {
                let text = format!("Couldn't save {name}'s Workshop draft. {e}");
                bench.update(cx, |b, cx| b.set_status(&text, cx)).ok();
                return;
            }
            this.update(cx, |this, cx| {
                match saved {
                    Ok(outcome) => {
                        this.media_moved(&outcome.moved, cx);
                        this.media_folder = outcome.media_folder;
                        if let Some(done) = done {
                            this.draft_status = done;
                        }
                    }
                    Err(e) => this.show_error(format!("Couldn't save the Workshop draft. {e}"), Some(detail_of(&e))),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Points every version's thumbnail and gallery, and the form, at media moved out of `zone`.
    pub(super) fn media_moved(&mut self, moved: &MovedMedia, cx: &mut Context<Self>) {
        for profile in &mut self.profiles.profiles {
            files::remap_media_paths(profile.item_mut(), &self.zone, moved);
        }
        let thumbnail = self.thumbnail.read(cx).value().to_string();
        let remapped = files::remap_media_path(&thumbnail, &self.zone, moved);
        let gallery: Vec<String> = self.gallery.iter().map(|g| files::remap_media_path(g, &self.zone, moved)).collect();
        if remapped != thumbnail {
            self.thumbnail_set(remapped, cx);
        }
        self.gallery = gallery;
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
        self.load_form(window, cx);
        self.refresh_checks(cx);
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
        self.load_form(window, cx);
        self.refresh_checks(cx);
        self.save_draft(None, cx);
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
        self.save_draft(None, cx);
        cx.notify();
    }

    pub(super) fn delete_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles.profiles.len() <= 1 {
            return;
        }
        self.profiles.profiles.remove(self.active);
        self.active = 0;
        self.profiles.active_profile_id = self.profiles.profiles[0].id.clone();
        self.load_form(window, cx);
        self.refresh_checks(cx);
        self.save_draft(None, cx);
        cx.notify();
    }
}

/// "Stop the upload?" (BB-WS-09). `close_window` closes the main window once stopped (closing the app).
pub(super) fn confirm_stop(model: Entity<PublishModel>, close_window: bool, window: &mut Window, cx: &mut App) {
    titanium::overlay::confirm(
        window,
        cx,
        bb_workshop::flow::STOP_UPLOAD_TITLE,
        bb_workshop::flow::STOP_UPLOAD_MESSAGE,
        Verb::new(bb_workshop::flow::STOP_UPLOAD_BUTTON),
        true,
        move |window, cx| {
            // The upload may have finished while the question was open: nothing left to stop.
            model.update(cx, |m, cx| {
                if m.flow.is_uploading() {
                    m.stop_upload(cx);
                }
            });
            if close_window {
                window.remove_window();
            }
        },
    );
}

#[derive(Clone, Copy)]
enum Edited {
    Text,
    Description,
    Thumbnail,
}

/// The raw error behind a Workshop file failure, for the footer's tooltip.
pub(super) fn detail_of(error: &files::WorkshopFileError) -> String {
    match error {
        files::WorkshopFileError::Io { source, .. } => source.to_string(),
        other => other.to_string(),
    }
}
