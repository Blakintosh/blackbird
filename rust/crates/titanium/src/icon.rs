//! The icon set both apps use. A closed enum, so screens can't reach for arbitrary glyphs.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon as KitIcon, Sizable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Build,
    Check,
    ChevronDown,
    ChevronRight,
    Close,
    Folder,
    /// The app mark (Blackbird's bird; Apex swaps its own in later).
    Logo,
    Link,
    Upload,
    Star,
    Filter,
    Sun,
    Error,
    Info,
    Minus,
    Square,
    More,
    Play,
    Plus,
    Search,
    Warning,
    /// An update to download or install.
    Download,
    CircleCheck,
    CircleDashed,
    /// A program without an icon of its own.
    AppWindow,
}

impl Icon {
    fn name(self) -> IconName {
        match self {
            Icon::Build => IconName::ArrowUpFromLine,
            Icon::Check => IconName::Check,
            Icon::ChevronDown => IconName::ChevronDown,
            Icon::ChevronRight => IconName::ChevronRight,
            Icon::Close => IconName::X,
            Icon::Folder => IconName::Folder,
            Icon::Logo => IconName::Bird,
            Icon::Link => IconName::Link,
            Icon::Upload => IconName::Upload,
            Icon::Star => IconName::Star,
            Icon::Filter => IconName::Funnel,
            Icon::Sun => IconName::Sun,
            Icon::Error => IconName::CircleX,
            Icon::Info => IconName::Info,
            Icon::Minus => IconName::Minus,
            Icon::Square => IconName::Square,
            Icon::More => IconName::Ellipsis,
            Icon::Play => IconName::Play,
            Icon::Plus => IconName::Plus,
            Icon::Search => IconName::Search,
            Icon::Warning => IconName::TriangleAlert,
            Icon::Download => IconName::ArrowDown,
            Icon::CircleCheck => IconName::CircleCheck,
            Icon::CircleDashed => IconName::CircleDashed,
            Icon::AppWindow => IconName::AppWindow,
        }
    }

    pub(crate) fn kit(self) -> KitIcon {
        KitIcon::new(self.name())
    }

    pub(crate) fn xsmall(self) -> KitIcon {
        KitIcon::new(self.name()).xsmall()
    }

    pub(crate) fn large(self) -> KitIcon {
        KitIcon::new(self.name()).large()
    }

    pub(crate) fn small(self) -> KitIcon {
        KitIcon::new(self.name()).small()
    }
}
