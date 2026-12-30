use crate::{
    logos::PROFILE_LOGOS,
    palettes::{COLOR_NAMES, palette},
};
use std::collections::HashMap;

pub const PHONE_ICON: &[u8] = include_bytes!("../../nimbeam/assets/phone.png");

/// The page for phones with the colours and logos in it, from the computer itself or a relay.
pub fn phone_page(relay: bool) -> String {
    let page = include_str!("../../nimbeam/assets/phone.html");
    let chinese = serde_json::json!(nimbeam_locale::chinese_for_phones()).to_string();
    page.replacen("/*STYLE*/{}", &style(), 1)
        .replacen("/*CHINESE*/{}", &chinese.replace("</", "<\\/"), 1)
        .replacen("const RELAY = false", &format!("const RELAY = {relay}"), 1)
}

fn style() -> String {
    let colors = |dark| -> HashMap<_, _> {
        let palette = palette("", dark, &[]);
        let hex = |value: u32| format!("#{value:08x}");
        COLOR_NAMES.into_iter().zip(palette.rgba.map(hex)).collect()
    };
    serde_json::json!({
        "light": colors(false),
        "dark": colors(true),
        "logos": HashMap::from(PROFILE_LOGOS),
    })
    .to_string()
    .replace("</", "<\\/")
}
