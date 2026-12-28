//! The Publish dialog's view (C# `PublishDialog.axaml`): the preflight banner over two columns — Title and
//! Visibility, Description with its BBCode toolbar and preview, Changelog and Tags on the left; Workshop version,
//! Thumbnail and Gallery on the right — and the footer with the draft, upload, error or success line.

use bb_workshop::bbcode::{Format, PREVIEW_PLACEHOLDER, PreviewLine};
use bb_workshop::flow::{self, PublishState};
use bb_workshop::form::{self, BannerLevel, VISIBILITY_OPTIONS, WORKSHOP_TAGS};
use bb_workshop::preflight::{CHANGELOG_MAX_BYTES, Check, DESCRIPTION_MAX_BYTES, Section, Severity};
use titanium::prelude::*;

use super::model::PublishModel;
use super::{BbBold, BbItalic, BbUnderline};

type Model = Entity<PublishModel>;
type Action = Box<dyn Fn(&mut Window, &mut App)>;

fn on<E: 'static>(
    m: &Model,
    f: impl Fn(&mut PublishModel, &mut Window, &mut Context<PublishModel>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let m = m.clone();
    move |_: &E, window: &mut Window, cx: &mut App| m.update(cx, |model, cx| f(model, window, cx))
}

fn act(
    m: &Model,
    f: impl Fn(&mut PublishModel, &mut Window, &mut Context<PublishModel>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let m = m.clone();
    move |window: &mut Window, cx: &mut App| m.update(cx, |model, cx| f(model, window, cx))
}

/// What's wrong with a field, on the line under it.
fn problem(checks: &[Check], section: Section) -> Option<Stack> {
    let check = form::section_problem(checks, section)?;
    Some(
        hstack()
            .gap(Space::S1_5)
            .align(Align::Center)
            .child(severity_glyph(check.severity))
            .child(vstack().grow().child(text(Text::Caption, check.detail.clone()).fg(Fg::Muted))),
    )
}

fn label(label: &'static str) -> impl IntoElement {
    text(Text::BodyStrong, label)
}

fn severity_glyph(severity: Severity) -> Glyph {
    match severity {
        Severity::Blocker => Glyph::new(Icon::Error, Some(Intent::Danger), "Blocker"),
        Severity::Warning => Glyph::new(Icon::Warning, Some(Intent::Caution), "Warning"),
        Severity::Info => Glyph::new(Icon::Info, Some(Intent::Accent), "Info"),
        Severity::Ok => Glyph::new(Icon::Check, Some(Intent::Positive), "OK"),
    }
}

impl PublishModel {
    /// The dialog for this render.
    pub(super) fn spec(&self, m: &Model, cx: &App) -> DialogSpec {
        let item = self.form_item_from(cx);
        let state = self.flow.state().clone();
        let uploading = self.flow.is_uploading();
        let published = matches!(state, PublishState::Published { .. });
        let body = vstack().gap(Space::S4).child(self.banner(m)).child(
            hstack().gap(Space::S8).align(Align::Start).child(self.left_column(m, cx)).child(self.right_column(m, cx)),
        );
        let (verb, primary): (String, Action) = match state {
            PublishState::Published { file_id, needs_legal_agreement } => {
                let url = if needs_legal_agreement {
                    flow::WORKSHOP_AGREEMENT_URL.to_owned()
                } else {
                    bb_workshop::published::page_url(file_id)
                };
                let verb = if needs_legal_agreement { "Open Workshop agreement" } else { "Open Workshop page" };
                (verb.into(), Box::new(move |_, cx: &mut App| cx.open_url(&url)))
            }
            _ => (form::publish_verb(&item).into(), Box::new(act(m, |model, window, cx| model.publish(window, cx)))),
        };
        let blocked = match &state {
            PublishState::Preflight { reason } => Some(SharedString::from(*reason)),
            _ if self.pulling => Some("Publishing unlocks once the pull from Workshop finishes.".into()),
            _ => None,
        };
        let cancel = match state {
            _ if uploading => "Cancel",
            PublishState::Published { .. } => "Done",
            _ => "Close",
        };
        let subtitle = form::header_subtitle(&[&self.name, self.type_label()]);
        let guard = m.clone();
        let closing = m.clone();
        DialogSpec::new("Publish to Workshop", body, Verb::new(verb), move |window, cx| primary(window, cx))
            .subtitle(subtitle)
            .width(Width::Wide)
            .blocked(blocked)
            .hide_primary(uploading)
            .cancel(cancel)
            .error(if published { None } else { self.error.as_ref().map(|(e, _)| SharedString::from(e.clone())) })
            .status(self.footer_status(published))
            .guard_close(move |window, cx| guard.update(cx, |model, cx| model.may_close(window, cx)))
            .on_close(move |_, cx| closing.update(cx, |model, cx| model.closed(cx)))
    }

    fn footer_status(&self, published: bool) -> AnyElement {
        if self.flow.is_uploading() {
            let fraction = self.flow.progress_percent().map(|p| f32::from(p) / 100.0);
            return hstack()
                .gap(Space::S3)
                .align(Align::Center)
                .child(vstack().width(Width::FieldShort).child(ProgressLine::new(fraction)))
                .child(text(Text::Caption, self.flow.status_text().unwrap_or_default()).fg(Fg::Muted))
                .into_any_element();
        }
        if published {
            let needs = matches!(self.flow.state(), PublishState::Published { needs_legal_agreement: true, .. });
            let glyph = if needs {
                Glyph::new(Icon::Warning, Some(Intent::Caution), "Warning")
            } else {
                Glyph::new(Icon::Check, Some(Intent::Positive), "Published")
            };
            return hstack()
                .gap(Space::S2)
                .align(Align::Center)
                .child(glyph)
                .child(text(Text::Caption, self.flow.status_text().unwrap_or_default()))
                .into_any_element();
        }
        let line = if self.draft_status.is_empty() { form::DRAFT_HINT.to_owned() } else { self.draft_status.clone() };
        text(Text::Caption, line).fg(Fg::Muted).into_any_element()
    }

    fn banner(&self, m: &Model) -> AnyElement {
        if self.checks.is_empty() {
            return vstack().into_any_element();
        }
        let banner = form::banner(&self.checks);
        let (intent, icon) = match banner.level {
            BannerLevel::Blocker => (Intent::Danger, Icon::Error),
            BannerLevel::Warning => (Intent::Caution, Icon::Warning),
            BannerLevel::Info => (Intent::Accent, Icon::Info),
            BannerLevel::Ok => (Intent::Positive, Icon::Check),
        };
        let rows = self
            .checks
            .iter()
            .enumerate()
            .filter(|(_, check)| self.banner_expanded || form::stands_out(check))
            .map(|(i, check)| {
                let mut row =
                    CheckRow::new(("check", i), severity_glyph(check.severity), check.title, check.detail.clone())
                        .tooltip(check.tooltip.clone());
                for (n, action) in [&check.primary, &check.secondary].into_iter().flatten().enumerate() {
                    let kind = action.kind.clone();
                    let m = m.clone();
                    row = row.action(
                        Button::new(("check-action", i * 2 + n), action.label).size(ControlSize::Compact).on_click(
                            move |_, window, cx| {
                                let kind = kind.clone();
                                m.update(cx, |model, cx| model.check_action(kind, window, cx));
                            },
                        ),
                    );
                }
                row.into_any_element()
            })
            .collect();
        let mut el = Banner::new("preflight", intent, icon, banner.summary).rows(rows, true);
        if !self.checks.iter().all(form::stands_out) {
            el = el.toggle(
                self.banner_expanded,
                act(m, |model, _, cx| {
                    model.banner_expanded = !model.banner_expanded;
                    cx.notify();
                }),
            );
        }
        el.into_any_element()
    }

    fn left_column(&self, m: &Model, cx: &App) -> Stack {
        vstack()
            .grow()
            .gap(Space::S4)
            .child(self.title_row(m))
            .child(self.description_block(m, cx))
            .child(self.changelog_block(m, cx))
            .child(self.tags_block(m))
    }

    /// The title and who can see the item.
    fn title_row(&self, m: &Model) -> Stack {
        let visibility = VISIBILITY_OPTIONS
            .iter()
            .map(|(name, v)| {
                let (m, v) = (m.clone(), *v);
                MenuEntry::item(*name, move |_, cx| m.update(cx, |model, cx| model.set_visibility(v, cx)))
                    .checked(v == self.visibility)
            })
            .collect();
        hstack()
            .gap(Space::S4)
            .align(Align::Start)
            .child(
                vstack()
                    .grow()
                    .gap(Space::S2)
                    .child(label("Title"))
                    .child(TextField::new(&self.title))
                    .children(problem(&self.checks, Section::Title)),
            )
            .child(
                vstack().width(Width::FieldShort).gap(Space::S2).child(label("Visibility")).child(
                    MenuButton::new("visibility", form::visibility_label(self.visibility), visibility).outlined(),
                ),
            )
    }

    /// The description with its formatting buttons and a preview beside it.
    fn description_block(&self, m: &Model, cx: &App) -> Stack {
        let description = self.description.read(cx).value();
        let format = |id: &'static str, name: &'static str, f: Format| {
            Button::new(id, name)
                .kind(ButtonKind::Ghost)
                .size(ControlSize::Compact)
                .on_click(on(m, move |model, window, cx| model.format_description(f, window, cx)))
        };
        let toolbar = hstack()
            .gap(Space::S0_5)
            .child(format("bb-bold", "B", Format::Bold))
            .child(format("bb-italic", "I", Format::Italic))
            .child(format("bb-underline", "U", Format::Underline))
            .child(format("bb-heading", "H1", Format::Heading))
            .child(format("bb-link", "Link", Format::Link))
            .child(format("bb-list", "List", Format::List))
            .child(format("bb-quote", "Quote", Format::Quote))
            .child(format("bb-code", "Code", Format::Code));
        let (bold, italic, underline) = (m.clone(), m.clone(), m.clone());
        let editor = key_scope("BbCode", &self.bbcode_focus)
            .on_action(move |_: &BbBold, w, cx| {
                bold.update(cx, |model, cx| model.format_description(Format::Bold, w, cx))
            })
            .on_action(move |_: &BbItalic, w, cx| {
                italic.update(cx, |model, cx| model.format_description(Format::Italic, w, cx))
            })
            .on_action(move |_: &BbUnderline, w, cx| {
                underline.update(cx, |model, cx| model.format_description(Format::Underline, w, cx))
            })
            .child(TextArea::new(&self.description, AreaHeight::Tall).mono());
        vstack()
            .gap(Space::S2)
            .child(
                hstack()
                    .gap(Space::S2)
                    .align(Align::Center)
                    .child(label("Description"))
                    .child(spacer())
                    .child(text(Text::Caption, form::byte_count(&description, DESCRIPTION_MAX_BYTES)).fg(Fg::Muted))
                    .child(Self::copy_button(m, "copy-description", "description", description.clone())),
            )
            .child(toolbar)
            .child(
                hstack()
                    .gap(Space::S4)
                    .align(Align::Stretch)
                    .child(vstack().grow().child(editor))
                    .child(self.preview_card()),
            )
            .children(problem(&self.checks, Section::Description))
    }

    /// What changed, for this upload's change note.
    fn changelog_block(&self, m: &Model, cx: &App) -> Stack {
        let changelog = self.changelog.read(cx).value();
        vstack()
            .gap(Space::S2)
            .child(
                hstack()
                    .gap(Space::S2)
                    .align(Align::Center)
                    .child(label("Changelog"))
                    .child(spacer())
                    .child(text(Text::Caption, form::byte_count(&changelog, CHANGELOG_MAX_BYTES)).fg(Fg::Muted))
                    .child(Self::copy_button(m, "copy-changelog", "changelog", changelog.clone())),
            )
            .child(TextArea::new(&self.changelog, AreaHeight::Short))
            .children(problem(&self.checks, Section::Changelog))
    }

    /// Copies a field's text.
    fn copy_button(m: &Model, id: &'static str, what: &'static str, value: SharedString) -> Button {
        Button::new(id, "Copy").kind(ButtonKind::Ghost).size(ControlSize::Compact).on_click(on(
            m,
            move |model, _, cx| {
                if value.trim().is_empty() {
                    model.show_status(format!("The {what} is empty"));
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
                    model.show_status(format!("Copied the {what}"));
                }
                cx.notify();
            },
        ))
    }

    /// The Workshop tags, six to a row.
    fn tags_block(&self, m: &Model) -> Stack {
        let selected = self.tags.iter().filter(|t| **t).count();
        let tag_rows = WORKSHOP_TAGS.chunks(6).enumerate().map(|(row, chunk)| {
            hstack().gap(Space::S2).children(chunk.iter().enumerate().map(|(col, tag)| {
                let i = row * 6 + col;
                let m = m.clone();
                vstack().grow().child(
                    Checkbox::new(("tag", i), *tag, self.tags[i])
                        .on_toggle(move |on, _, cx| m.update(cx, |model, cx| model.toggle_tag(i, on, cx))),
                )
            }))
        });
        vstack()
            .gap(Space::S2)
            .child(
                hstack()
                    .justify(Justify::Between)
                    .child(label("Tags"))
                    .child(text(Text::Caption, form::tags_selected(selected)).fg(Fg::Muted)),
            )
            .children(tag_rows)
    }

    fn preview_card(&self) -> Stack {
        let lines: Vec<AnyElement> = match &self.preview {
            None => vec![text(Text::Body, PREVIEW_PLACEHOLDER).fg(Fg::Muted).into_any_element()],
            Some(lines) => lines
                .iter()
                .map(|line| match line {
                    PreviewLine::Rule => divider().into_any_element(),
                    PreviewLine::Text { heading, code, quote, list_depth, bullet, runs } => {
                        let body: String = runs.iter().map(|r| r.text.as_str()).collect();
                        let bold = !runs.is_empty() && runs.iter().all(|r| r.bold || r.text.trim().is_empty());
                        let style = match (heading, code) {
                            (1, _) => Text::Subhead,
                            (2 | 3, _) => Text::BodyStrong,
                            (_, true) => Text::MonoSmall,
                            _ if bold => Text::BodyStrong,
                            _ => Text::Body,
                        };
                        let indent = "    ".repeat(*list_depth);
                        hstack()
                            .gap(Space::S1)
                            .children(bullet.as_ref().map(|b| text(Text::Body, format!("{indent}{b}")).fg(Fg::Muted)))
                            .child(text(style, body).fg(if *quote { Fg::Muted } else { Fg::Default }))
                            .into_any_element()
                    }
                })
                .collect(),
        };
        panel(Surface::Sunken)
            .grow()
            .border(Border::Default)
            .radius(Radius::Md)
            .pad(Space::S3)
            .gap(Space::S1_5)
            .child(text(Text::Caption, "Preview").fg(Fg::Muted))
            .children(lines)
    }

    fn right_column(&self, m: &Model, cx: &App) -> Stack {
        vstack()
            .width(Width::Aside)
            .gap(Space::S4)
            .child(self.version_block(m))
            .child(self.thumbnail_block(m, cx))
            .child(self.gallery_block(m))
    }

    /// Which Workshop item this form publishes to.
    fn version_block(&self, m: &Model) -> Stack {
        let active = self.active_profile();
        let versions = self
            .profiles
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let m = m.clone();
                MenuEntry::item(p.name.clone(), move |window, cx| {
                    m.update(cx, |model, cx| model.select_version(i, window, cx))
                })
                .checked(i == self.active)
            })
            .collect();
        let can_delete =
            (self.profiles.profiles.len() <= 1).then_some("A project needs at least one Workshop version.");
        let manage = vec![
            MenuEntry::item("New version…", super::versions::prompt(m, super::versions::Prompt::New)),
            MenuEntry::item("Duplicate…", super::versions::prompt(m, super::versions::Prompt::Duplicate)),
            MenuEntry::item("Rename…", super::versions::prompt(m, super::versions::Prompt::Rename)),
            MenuEntry::Separator,
            MenuEntry::item("Delete…", super::versions::confirm_delete(m)).disabled(can_delete),
        ];
        vstack()
            .gap(Space::S2)
            .child(label("Workshop version"))
            .child(
                hstack()
                    .gap(Space::S2)
                    .child(vstack().grow().child(MenuButton::new("version", active.name.clone(), versions).outlined()))
                    .child(
                        MenuButton::new("manage-versions", "Manage Workshop versions", manage)
                            .icon(Icon::More)
                            .outlined(),
                    ),
            )
            .child(text(Text::Caption, form::workshop_id_label(&active.item())).fg(Fg::Muted))
    }

    /// The item's picture.
    fn thumbnail_block(&self, m: &Model, cx: &App) -> Stack {
        let thumb_path = self.thumbnail.read(cx).value().to_string();
        let thumb = (!thumb_path.trim().is_empty()).then(|| std::path::PathBuf::from(thumb_path.trim()));
        let browse = {
            let m = m.clone();
            Button::new("browse-thumbnail", "Browse…").on_click(move |_, _, cx| {
                let picked = pick_files(false, "Choose a thumbnail".into(), cx);
                let m = m.clone();
                m.update(cx, |model, cx| {
                    let window = model.window_handle();
                    model.picker = Some(cx.spawn(async move |this, cx| {
                        if let Some(path) = picked.await.and_then(|p| p.into_iter().next()) {
                            window
                                .update(cx, |_, window, cx| {
                                    this.update(cx, |model, cx| model.set_thumbnail(path, window, cx))
                                })
                                .ok();
                        }
                    }));
                });
            })
        };
        vstack()
            .gap(Space::S2)
            .child(label("Thumbnail"))
            .child(Thumbnail::new("thumbnail-preview", thumb, ThumbSize::Large, "No thumbnail"))
            .child(hstack().gap(Space::S2).child(vstack().grow().child(TextField::new(&self.thumbnail))).child(browse))
            .children(problem(&self.checks, Section::Thumbnail))
    }

    /// The extra pictures.
    fn gallery_block(&self, m: &Model) -> Stack {
        let rows = self.gallery.iter().enumerate().map(|(i, path)| {
            let m = m.clone();
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            ListRow::new(("gallery", i), name)
                .detail(path.clone())
                .leading(Thumbnail::new(("gallery-thumb", i), Some(path.into()), ThumbSize::Small, "Gallery image"))
                .selected(self.gallery_selected == Some(i))
                .on_click(move |_, cx| {
                    m.update(cx, |model, cx| {
                        model.gallery_selected = Some(i);
                        cx.notify();
                    })
                })
        });
        let add = {
            let m = m.clone();
            Button::new("add-gallery", "Add…").on_click(move |_, _, cx| {
                let picked = pick_files(true, "Add gallery images".into(), cx);
                let m = m.clone();
                m.update(cx, |model, cx| {
                    model.picker = Some(cx.spawn(async move |this, cx| {
                        if let Some(paths) = picked.await {
                            this.update(cx, |model, cx| model.add_gallery(paths, cx)).ok();
                        }
                    }));
                });
            })
        };
        let mut remove = Button::new("remove-gallery", "Remove");
        remove = if self.gallery_selected.is_some() {
            remove.on_click(on(m, |model, _, cx| model.remove_gallery(cx)))
        } else {
            remove.disabled("Choose an image first.")
        };
        let mut open_media = IconButton::new("open-media", Icon::Folder, "Open the Workshop media folder");
        open_media = match &self.media_folder {
            Some(folder) => {
                let folder = folder.clone();
                open_media.on_click(move |_, _, cx| cx.open_with_system(&folder))
            }
            None => open_media
                .disabled("This project has no workshop_media folder yet. Pulling from the Workshop creates it."),
        };
        vstack()
            .gap(Space::S2)
            .child(
                hstack()
                    .justify(Justify::Between)
                    .child(label("Gallery images"))
                    .child(text(Text::Caption, form::image_count(self.gallery.len())).fg(Fg::Muted)),
            )
            .child(panel(Surface::Sunken).border(Border::Default).radius(Radius::Md).pad(Space::S1).children(rows))
            .child(hstack().gap(Space::S2).child(add).child(remove).child(spacer()).child(open_media))
            .children(problem(&self.checks, Section::Gallery))
    }
}
