//! The scales. App code names a token; only Titanium turns it into a length.

use gpui_kit::{FontWeight, Pixels, px};

/// Spacing on a 4 px rhythm. Use for gaps and padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    S0,
    S0_5,
    S1,
    S1_5,
    S2,
    S2_5,
    S3,
    S4,
    S5,
    S6,
    S8,
    S10,
}

impl Space {
    pub(crate) fn px(self) -> Pixels {
        px(match self {
            Space::S0 => 0.,
            Space::S0_5 => 2.,
            Space::S1 => 4.,
            Space::S1_5 => 6.,
            Space::S2 => 8.,
            Space::S2_5 => 10.,
            Space::S3 => 12.,
            Space::S4 => 16.,
            Space::S5 => 20.,
            Space::S6 => 24.,
            Space::S8 => 32.,
            Space::S10 => 40.,
        })
    }
}

/// Corner radii by role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radius {
    /// 3 px: chips, kbd.
    Xs,
    /// 4 px: inputs, buttons.
    Sm,
    /// 6 px: menus, popovers.
    Md,
    /// 8 px: dialogs.
    Lg,
    /// 10 px: the content card.
    Xl,
    Full,
}

impl Radius {
    pub(crate) fn px(self) -> Pixels {
        px(match self {
            Radius::Xs => 3.,
            Radius::Sm => 4.,
            Radius::Md => 6.,
            Radius::Lg => 8.,
            Radius::Xl => 10.,
            Radius::Full => 9999.,
        })
    }
}

/// Control heights. The hit area is never below 24 × 24.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlSize {
    Compact,
    #[default]
    Default,
    Large,
}

impl ControlSize {
    pub(crate) fn height(self) -> Pixels {
        px(match self {
            ControlSize::Compact => 24.,
            ControlSize::Default => 28.,
            ControlSize::Large => 32.,
        })
    }

    pub(crate) fn pad_x(self) -> Pixels {
        px(match self {
            ControlSize::Compact => 8.,
            ControlSize::Default => 10.,
            ControlSize::Large => 14.,
        })
    }

    pub(crate) fn text(self) -> Text {
        match self {
            ControlSize::Compact => Text::Caption,
            ControlSize::Default | ControlSize::Large => Text::Body,
        }
    }
}

/// Text styles: size / line height / weight, and the face they use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    Micro,
    Caption,
    Body,
    BodyStrong,
    Subhead,
    /// Dialog titles. Sora.
    Title,
    /// Empty states. Sora.
    Display,
    Mono,
    MonoSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    Ui,
    Display,
    Mono,
}

impl Text {
    pub(crate) fn metrics(self) -> (Pixels, Pixels, FontWeight, Face) {
        let (size, line, weight, face) = match self {
            Text::Micro => (11., 14., FontWeight::NORMAL, Face::Ui),
            Text::Caption => (12., 16., FontWeight::NORMAL, Face::Ui),
            Text::Body => (13., 18., FontWeight::NORMAL, Face::Ui),
            Text::BodyStrong => (13., 18., FontWeight::SEMIBOLD, Face::Ui),
            Text::Subhead => (15., 20., FontWeight::MEDIUM, Face::Ui),
            Text::Title => (19., 26., FontWeight::SEMIBOLD, Face::Display),
            Text::Display => (22., 30., FontWeight::SEMIBOLD, Face::Display),
            Text::Mono => (12.5, 20., FontWeight::NORMAL, Face::Mono),
            Text::MonoSmall => (12., 16., FontWeight::NORMAL, Face::Mono),
        };
        (px(size), px(line), weight, face)
    }
}

impl Text {
    /// The font family this style uses.
    pub fn family(self) -> &'static str {
        self.metrics().3.family()
    }
}

impl Face {
    /// Font families. Segoe UI Variable ships with Windows 11 (Segoe UI on 10). Sora and IBM Plex Mono are
    /// bundled through Titanium's assets once the font files are added; until then the fallbacks apply.
    pub(crate) fn family(self) -> &'static str {
        match self {
            Face::Ui => "Segoe UI Variable Text",
            // Sora once a TTF is bundled; until then the matching Segoe display optical size.
            Face::Display => "Segoe UI Variable Display",
            Face::Mono => "IBM Plex Mono",
        }
    }
}

/// Fixed widths for fields, pickers, dialogs and the steps column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    FieldShort,
    FieldMedium,
    Picker380,
    Picker430,
    Dialog480,
    Dialog560,
    /// The only wide dialog (Publish); listed in xtask/lint/exceptions.toml.
    Wide,
    StepsColumn,
    /// A row's trailing icon button (24 px hit area plus its gap), reserved even when the button is hidden.
    IconSlot,
    /// 320: a side column in a tool window or the Publish dialog (Export2Rust output, Workshop images).
    Aside,
}

impl Width {
    pub fn px(self) -> f32 {
        match self {
            Width::FieldShort => 160.,
            Width::FieldMedium => 260.,
            Width::Picker380 => 380.,
            Width::Picker430 => 430.,
            Width::Dialog480 => 480.,
            Width::Dialog560 => 560.,
            Width::Wide => 960.,
            Width::StepsColumn => 300.,
            Width::IconSlot => 28.,
            Width::Aside => 320.,
        }
    }
}
