//! The icon set both apps use. A closed enum, so screens can't reach for arbitrary glyphs.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon as KitIcon, Sizable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Build,
    Check,
    ChevronDown,
    Close,
    Folder,
    More,
    Play,
    Plus,
    Search,
    Warning,
}

impl Icon {
    fn name(self) -> IconName {
        match self {
            Icon::Build => IconName::ArrowUpFromLine,
            Icon::Check => IconName::Check,
            Icon::ChevronDown => IconName::ChevronDown,
            Icon::Close => IconName::X,
            Icon::Folder => IconName::Folder,
            Icon::More => IconName::Ellipsis,
            Icon::Play => IconName::Play,
            Icon::Plus => IconName::Plus,
            Icon::Search => IconName::Search,
            Icon::Warning => IconName::TriangleAlert,
        }
    }

    pub(crate) fn small(self) -> KitIcon {
        KitIcon::new(self.name()).small()
    }
}
