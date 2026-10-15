//! Each line breaks one app-tier rule. The comment names what must be reported.
use gpui_kit::*;

pub fn raw_styling() -> Div {
    // gpui::div, gpui::rgb, gpui::Styled::bg, gpui::Styled::p_4, gpui::Div
    div().bg(rgb(0xff0000)).p_4()
}

pub fn raw_io() -> std::io::Result<Vec<u8>> {
    // std::thread::sleep, std::fs::read
    std::thread::sleep(std::time::Duration::from_millis(1));
    std::fs::read("settings.json")
}
