//! What a package is and what installing it does, with the choice between its versions and the installed ones.

use bb_packages::{Duplicate, FileState, Inspection, Prefer};
use titanium::prelude::*;

use super::{Packages, Ready, files};

/// The most rows a list in the dialog shows before it says how many more there are.
const MAX_ROWS: usize = 100;

fn megabytes(bytes: u64) -> String {
    let megabytes = bytes as f64 / (1024.0 * 1024.0);
    if megabytes < 1024.0 { format!("{megabytes:.1} MB") } else { format!("{:.2} GB", megabytes / 1024.0) }
}

/// Up to [`MAX_ROWS`] one-line rows, and how many didn't fit.
fn rows(id: &'static str, count: usize, lines: impl Iterator<Item = String>) -> Vec<AnyElement> {
    let more = (count > MAX_ROWS).then(|| format!("and {} more", count - MAX_ROWS));
    let list = lines.take(MAX_ROWS).chain(more).map(|line| text(Text::MonoSmall, line).fg(Fg::Muted));
    vec![vstack().gap(Space::S0_5).scroll(id).max_height(ListHeight::Short).children(list).into_any_element()]
}

fn heading(title: &'static str, content: SharedString) -> Stack {
    vstack().gap(Space::S1).child(text(Text::BodyStrong, title)).child(text(Text::Caption, content).fg(Fg::Muted))
}

fn asset(duplicate: &Duplicate) -> String {
    format!("{} {} in {}", duplicate.kind, duplicate.name, duplicate.file)
}

/// Shows or hides a banner's rows.
fn flip(
    packages: &Entity<Packages>,
    shown: fn(&mut Packages) -> &mut bool,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let packages = packages.clone();
    move |_, cx| {
        packages.update(cx, |s, cx| {
            let shown = shown(s);
            *shown = !*shown;
            cx.notify();
        });
    }
}

/// What the package and the Mod Tools have different versions of, and the choice between them.
fn shared(package: &Inspection, state: &Packages, packages: &Entity<Packages>) -> Stack {
    const CHOICES: [Prefer; 3] = [Prefer::Newest, Prefer::Package, Prefer::Installed];
    let uses_package = |newer: bool| match state.prefer {
        Prefer::Newest => newer,
        Prefer::Package => true,
        Prefer::Installed => false,
    };
    let count = package.shared.len();
    let from_package = package.shared.iter().filter(|s| uses_package(s.newer)).count();
    let title = if count == 1 { "1 shared item differs".into() } else { format!("{count} shared items differ") };
    let message = format!(
        "Uses {from_package} from this package and keeps {} installed. Removing the package undoes this.",
        count - from_package
    );
    let lines = package.shared.iter().map(|s| {
        let used = if uses_package(s.newer) { "this package" } else { "installed" };
        format!("{} · {used}", s.name)
    });
    let pick = packages.clone();
    let selected = CHOICES.iter().position(|c| *c == state.prefer).unwrap_or_default();
    let options = vec!["Newest".into(), "This package's".into(), "Installed".into()];
    vstack()
        .gap(Space::S2)
        .child(
            Banner::new("package-shared", Intent::Caution, Icon::Warning, title)
                .message(message)
                .rows(rows("shared-items", count, lines), state.show_shared)
                .toggle(state.show_shared, flip(packages, |s| &mut s.show_shared)),
        )
        .child(
            hstack()
                .gap(Space::S2)
                .align(Align::Center)
                .child(text(Text::Caption, "Versions to use").fg(Fg::Muted))
                .child(Segmented::new("package-prefer", "Versions to use", options, selected).compact().on_pick(
                    move |choice, _, cx| {
                        pick.update(cx, |s, cx| {
                            s.prefer = CHOICES[choice];
                            cx.notify();
                        });
                    },
                )),
        )
}

/// What the package is and what installing it does.
pub(super) fn summary(ready: &Ready, state: &Packages, packages: &Entity<Packages>) -> Stack {
    let package = &ready.package;
    let count = |state: FileState| package.with(state).count();
    let (new, same) = (count(FileState::New), count(FileState::Same));
    let mut facts = vec![format!("{} · {}", files(package.files.len()), megabytes(package.size()))];
    if same > 0 {
        facts.push(format!("{new} new, {same} already there"));
    }
    if let Some(version) = &package.installed {
        facts.push(format!("Replaces the installed version {version}").trim_end().to_string());
    }

    let mut body = vstack().gap(Space::S3);
    if let Some(description) = package.info.description.as_ref().filter(|d| !d.trim().is_empty()) {
        body = body.child(text(Text::Body, description.clone()));
    }
    let mut line = hstack().gap(Space::S2).align(Align::Center);
    line = line.child(vstack().grow().child(text(Text::Caption, facts.join(" · ")).fg(Fg::Muted)));
    if let Some(url) = package.info.website.clone().filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        let button = Button::new("package-website", "Website").kind(ButtonKind::Ghost).size(ControlSize::Compact);
        line = line.child(button.on_click(move |_, _, cx| cx.open_url(&url)));
    }
    body = body.child(line);

    if !package.shared.is_empty() {
        body = body.child(shared(package, state, packages));
    }
    let (left_out, duplicates): (Vec<_>, Vec<_>) = package.duplicates.iter().partition(|d| d.left_out);
    if !left_out.is_empty() {
        let title = if left_out.len() == 1 {
            "Your GDTs have 1 of its assets".into()
        } else {
            format!("Your GDTs have {} of its assets", left_out.len())
        };
        body = body.child(
            Banner::new("package-left-out", Intent::Accent, Icon::Info, title)
                .message("Yours are used, and the package's copies are left out.")
                .rows(rows("left-out-assets", left_out.len(), left_out.iter().map(|d| asset(d))), state.show_left_out)
                .toggle(state.show_left_out, flip(packages, |s| &mut s.show_left_out)),
        );
    }
    if !duplicates.is_empty() {
        let title = if duplicates.len() == 1 {
            "1 asset will be in two GDTs".into()
        } else {
            format!("{} assets will be in two GDTs", duplicates.len())
        };
        body = body.child(
            Banner::new("package-duplicates", Intent::Caution, Icon::Warning, title)
                .message("Other assets in the package derive from them. The Mod Tools report duplicates until your copies are deleted.")
                .rows(rows("duplicate-assets", duplicates.len(), duplicates.iter().map(|d| asset(d))), state.show_duplicates)
                .toggle(state.show_duplicates, flip(packages, |s| &mut s.show_duplicates)),
        );
    }
    if ready.readme.is_some() || ready.license.is_some() {
        body = body.child(
            vstack()
                .gap(Space::S3)
                .scroll("package-texts")
                .max_height(ListHeight::Short)
                .children(ready.readme.clone().map(|t| heading("Readme", t)))
                .children(ready.license.clone().map(|t| heading("Licence", t))),
        );
    }
    body
}
