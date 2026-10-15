//! OKLCH tokens, conversion to GPUI colours, and APCA contrast for the token tests.

use gpui_kit::{Hsla, Rgba};
use serde::Deserialize;

/// A colour as written in the token files: OKLCH lightness 0–1, chroma, hue in degrees, optional alpha.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(from = "OklchRepr")]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h: f32,
    pub alpha: f32,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OklchRepr {
    Opaque([f32; 3]),
    Alpha([f32; 4]),
}

impl From<OklchRepr> for Oklch {
    fn from(repr: OklchRepr) -> Self {
        match repr {
            OklchRepr::Opaque([l, c, h]) => Oklch { l, c, h, alpha: 1.0 },
            OklchRepr::Alpha([l, c, h, alpha]) => Oklch { l, c, h, alpha },
        }
    }
}

impl Oklch {
    /// Linear-light sRGB, before gamut clipping.
    fn linear_srgb(self) -> [f32; 3] {
        let (a, b) = {
            let h = self.h.to_radians();
            (self.c * h.cos(), self.c * h.sin())
        };
        let l_ = self.l + 0.396_337_78 * a + 0.215_803_76 * b;
        let m_ = self.l - 0.105_561_346 * a - 0.063_854_17 * b;
        let s_ = self.l - 0.089_484_18 * a - 1.291_485_5 * b;
        let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    /// Gamma-encoded sRGB in 0–1, clipped to gamut.
    pub fn srgb(self) -> [f32; 3] {
        self.linear_srgb().map(|v| {
            let v = v.clamp(0.0, 1.0);
            if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
        })
    }

    pub fn hsla(self) -> Hsla {
        let [r, g, b] = self.srgb();
        Rgba { r, g, b, a: self.alpha }.into()
    }

    /// The same colour at a different alpha (used for tints such as `accent-soft`).
    pub fn with_alpha(self, alpha: f32) -> Self {
        Oklch { alpha, ..self }
    }
}

/// APCA (W3 0.0.98G) lightness contrast of `text` on `background`. Positive for dark text on light,
/// negative for light text on dark; compare the absolute value against the floors in titanium.md.
pub fn apca(text: Oklch, background: Oklch) -> f32 {
    fn luminance(c: Oklch) -> f32 {
        let [r, g, b] = c.srgb().map(|v| v.powf(2.4));
        0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b
    }
    fn soft_clamp(y: f32) -> f32 {
        if y < 0.022 { y + (0.022 - y).powf(1.414) } else { y }
    }
    let txt = soft_clamp(luminance(text));
    let bg = soft_clamp(luminance(background));
    if (bg - txt).abs() < 0.000_5 {
        return 0.0;
    }
    let contrast =
        if bg > txt { (bg.powf(0.56) - txt.powf(0.57)) * 1.14 } else { (bg.powf(0.65) - txt.powf(0.62)) * 1.14 };
    let lc = if contrast.abs() < 0.1 {
        0.0
    } else if contrast > 0.0 {
        contrast - 0.027
    } else {
        contrast + 0.027
    };
    lc * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_black_convert_exactly() {
        let white = Oklch { l: 1.0, c: 0.0, h: 0.0, alpha: 1.0 }.srgb();
        let black = Oklch { l: 0.0, c: 0.0, h: 0.0, alpha: 1.0 }.srgb();
        assert!(white.iter().all(|v| (v - 1.0).abs() < 0.001), "{white:?}");
        assert!(black.iter().all(|v| v.abs() < 0.001), "{black:?}");
    }

    #[test]
    fn apca_matches_reference_points() {
        let black = Oklch { l: 0.0, c: 0.0, h: 0.0, alpha: 1.0 };
        let white = Oklch { l: 1.0, c: 0.0, h: 0.0, alpha: 1.0 };
        // Reference values from the APCA calculator: black on white ≈ 106, white on black ≈ −108.
        assert!((apca(black, white) - 106.0).abs() < 1.0, "{}", apca(black, white));
        assert!((apca(white, black) + 107.9).abs() < 1.0, "{}", apca(white, black));
    }
}
