use std::collections::HashMap;

use super::*;
use crate::model::{RemotePreview, Visibility};

fn local() -> WorkshopItem {
    let mut item = WorkshopItem {
        title: "Demo".into(),
        description: "Hi".into(),
        thumbnail: r"C:\m\thumb.png".into(),
        ..WorkshopItem::default()
    };
    item.set_tag_list(&["Zombies", "map"]);
    item.set_visibility(Visibility::Public);
    item.set_preview_image_list(&[r"C:\m\one.png", r"C:\m\two.jpg"]);
    item
}

fn image(index: u32, name: &str) -> RemotePreview {
    RemotePreview {
        index,
        url: format!("https://cdn.example/ugc/{index}/"),
        original_file_name: name.into(),
        preview_type: "Image".into(),
    }
}

fn remote() -> RemoteItem {
    let mut metadata = local();
    metadata.publisher_id = "42".into();
    metadata.set_tag_list(&["map", "Zombies"]);
    RemoteItem {
        metadata,
        thumbnail_url: "https://cdn.example/thumb".into(),
        additional_previews: vec![
            image(0, "ONE.png"),
            RemotePreview {
                index: 1,
                url: "abc".into(),
                original_file_name: String::new(),
                preview_type: "YouTubeVideo".into(),
            },
            image(2, "two.jpg"),
        ],
    }
}

#[test]
fn bb_ws_04_sync_matches_ignoring_tag_order_and_videos() {
    assert_eq!(sync_differences(&local(), &remote(), true), Vec::<&str>::new());
    assert!(sync_row(&local(), &remote(), true).is_none());
    // Tag text compares exactly, as in C#.
    let mut r = remote();
    r.metadata.set_tag_list(&["Map", "Zombies"]);
    assert_eq!(sync_differences(&local(), &r, true), ["tags"]);
}

#[test]
fn bb_ws_04_sync_row_lists_every_difference() {
    let mut r = remote();
    r.metadata.title = "Other".into();
    r.metadata.description = "Other".into();
    r.metadata.set_tag_list(&["Mod"]);
    r.metadata.set_visibility(Visibility::Private);
    r.additional_previews.push(image(3, "three.png"));
    let row = sync_row(&local(), &r, false).unwrap();
    assert_eq!(row.severity, Severity::Info);
    assert_eq!(row.title, "Workshop sync");
    assert_eq!(
        row.detail,
        "Steam has a different title, description, tags, visibility, thumbnail, and gallery. Pull from Workshop to replace this draft with Steam's copy."
    );
    assert_eq!(row.primary.unwrap().kind, ActionKind::PullWorkshop);
    assert_eq!(row.secondary.unwrap().kind, ActionKind::DismissInfo("Workshop sync".into()));
    assert_eq!(row.section, Some(Section::WorkshopSync));
}

#[test]
fn bb_ws_04_gallery_differs_by_name() {
    let mut r = remote();
    r.additional_previews[2].original_file_name = "renamed.jpg".into();
    assert_eq!(sync_differences(&local(), &r, true), ["gallery"]);
    // A remote image without a file name only counts by number.
    r.additional_previews[2].original_file_name = String::new();
    assert!(sync_differences(&local(), &r, true).is_empty());
}

struct FakeHttp(HashMap<String, Result<HttpResponse, String>>);

impl Http for FakeHttp {
    fn get(&self, url: &str) -> Result<HttpResponse, String> {
        self.0.get(url).cloned().unwrap_or_else(|| Err("404".into()))
    }
}

fn ok(body: &[u8], media_type: &str) -> Result<HttpResponse, String> {
    Ok(HttpResponse { body: body.to_vec(), media_type: Some(media_type.into()) })
}

#[test]
fn bb_ws_04_pull_downloads_without_overwriting_and_reuses_identical_files() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("workshop_media");
    std::fs::create_dir_all(&media).unwrap();
    std::fs::write(media.join("ONE.png"), b"one").unwrap(); // identical: reused
    std::fs::write(media.join("two.jpg"), b"old two").unwrap(); // different: kept, new one numbered

    let http = FakeHttp(HashMap::from([
        ("https://cdn.example/thumb".to_owned(), ok(b"thumb", "image/png")),
        ("https://cdn.example/ugc/0/".to_owned(), ok(b"one", "image/png")),
        ("https://cdn.example/ugc/2/".to_owned(), ok(b"new two", "image/jpeg")),
    ]));
    let pulled = download_workshop_media(&remote(), &media, "", &[], &http);
    assert!(pulled.errors.is_empty(), "{:?}", pulled.errors);
    assert_eq!(pulled.thumbnail, media.join("thumbnail.png").to_string_lossy());
    assert_eq!(
        pulled.gallery,
        [
            media.join("ONE.png").to_string_lossy().into_owned(),
            media.join("two (2).jpg").to_string_lossy().into_owned()
        ]
    );
    assert_eq!(std::fs::read(media.join("two.jpg")).unwrap(), b"old two");
    assert_eq!(pull_message(&pulled), PullMessage::Status("Pulled from the Workshop"));

    // The draft now matches Steam, numbered image and all, and pulling again changes nothing.
    let mut draft = local();
    apply_pulled(&mut draft, &remote().metadata, &pulled);
    assert!(sync_differences(&draft, &remote(), true).is_empty());
    assert_eq!(download_workshop_media(&remote(), &media, "", &[], &http), pulled);
    assert_eq!(std::fs::read_dir(&media).unwrap().count(), 4);
}

#[test]
fn bb_ws_04_failed_downloads_keep_local_media() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("workshop_media");
    let http = FakeHttp(HashMap::from([("https://cdn.example/ugc/0/".to_owned(), ok(b"one", "image/png"))]));
    let local_gallery = vec![r"C:\m\local.png".to_owned()];
    let pulled = download_workshop_media(&remote(), &media, r"C:\m\thumb.png", &local_gallery, &http);
    assert!(pulled.thumbnail_kept && pulled.gallery_kept);
    assert_eq!(pulled.thumbnail, r"C:\m\thumb.png");
    assert_eq!(pulled.gallery, local_gallery);
    assert_eq!(pulled.errors, ["thumbnail: 404", "two.jpg: 404"]);
    assert_eq!(
        pull_message(&pulled),
        PullMessage::Error {
            message: "Pulled from the Workshop, but 2 images couldn't be downloaded, so the thumbnail and gallery weren't changed.".into(),
            detail: "thumbnail: 404\ntwo.jpg: 404".into(),
        }
    );
}

#[test]
fn bb_ws_04_steam_without_thumbnail_clears_it() {
    let mut r = remote();
    r.thumbnail_url = String::new();
    r.additional_previews.clear();
    let pulled = download_workshop_media(&r, Path::new("unused"), r"C:\m\thumb.png", &[], &FakeHttp(HashMap::new()));
    assert_eq!(pulled, PulledMedia::default());
    let mut draft = local();
    draft.changelog = "keep me".into();
    apply_pulled(&mut draft, &r.metadata, &pulled);
    assert_eq!(draft.thumbnail, "");
    assert!(draft.preview_images.is_empty());
    assert_eq!(draft.changelog, "keep me");
}

#[test]
fn bb_ws_04_image_extension_and_safe_names() {
    assert_eq!(resolve_image_extension("https://x/a", "Shot.PNG", None), ".png");
    assert_eq!(resolve_image_extension("https://x/a/b.GIF?x=1.png", "", None), ".gif");
    assert_eq!(resolve_image_extension("https://x/a/", "notes.txt", Some("image/png")), ".png");
    assert_eq!(resolve_image_extension("not a url.png", "", None), ".jpg");
    assert_eq!(make_safe_file_name("a:b*c?.png"), "a_b_c_.png");
}
