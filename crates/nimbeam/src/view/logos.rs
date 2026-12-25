pub use super::profile_logos::PROFILE_LOGOS;
use cpui::{Bitmap, Response, Ui};
use zeno::{Fill, Mask, Transform};
pub const LOGO: f32 = 20.;

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.split_once(name)?
        .1
        .strip_prefix("=\"")?
        .split_once('"')
        .map(|(value, _)| value)
}

pub fn logo_pixels(svg: &str, dark: bool, side: u32) -> Option<Vec<u8>> {
    if !(1..=512).contains(&side) {
        return None;
    }
    let mut bounds = attribute(svg, "viewBox")?
        .split_ascii_whitespace()
        .map(|n| n.parse::<f32>().ok());
    let (x, y, w, h) = (
        bounds.next()??,
        bounds.next()??,
        bounds.next()??,
        bounds.next()??,
    );
    if w <= 0. || h <= 0. || ![x, y, w, h].iter().all(|v| v.is_finite()) {
        return None;
    }
    let scale = side as f32 / w.max(h);
    let transform = Transform::scale(scale, scale).then_translate(
        (side as f32 - w * scale) * 0.5 - x * scale,
        (side as f32 - h * scale) * 0.5 - y * scale,
    );
    let mut pixels = vec![0; side as usize * side as usize * 4];
    let mut paths = svg.split("<path ").skip(1).peekable();
    paths.peek()?;
    for path in paths {
        let tag = path.split_once('>')?.0;
        let d = attribute(tag, " d")?;
        let expanded = explicit_path(d)?;
        let d = expanded.as_str();
        zeno::validate_svg(d).ok()?;
        let fill = match attribute(tag, "fill")? {
            "currentColor" => {
                if dark {
                    0xe6e8ec
                } else {
                    0x15171c
                }
            }
            rgb => u32::from_str_radix(rgb.strip_prefix('#')?, 16).ok()?,
        };
        let rule = if attribute(tag, "fill-rule") == Some("evenodd") {
            Fill::EvenOdd
        } else {
            Fill::NonZero
        };
        let (mask, _) = Mask::new(d)
            .style(rule)
            .size(side, side)
            .transform(Some(transform))
            .render();
        let [_, r, g, b] = fill.to_be_bytes();
        for (px, a) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
            *px = [
                r,
                g,
                b,
                a + ((255 - u16::from(a)) * u16::from(px[3]) / 255) as u8,
            ];
        }
    }
    Some(pixels)
}

#[derive(Default)]
pub struct Logos {
    images: Vec<Option<Bitmap>>,
}
impl Logos {
    pub fn paint_logos<'a>(
        profiles: impl IntoIterator<Item = &'a str>,
        dark: bool,
        scale: f32,
    ) -> Self {
        let side = (LOGO * scale).round() as u32;
        let images = profiles
            .into_iter()
            .map(|svg| Bitmap::from_rgba(side, side, logo_pixels(svg, dark, side)?))
            .collect();
        Self { images }
    }
    pub fn logo<'a>(&'a self, index: usize, custom: Option<&'a Bitmap>) -> Option<&'a Bitmap> {
        custom.or_else(|| self.images.get(index)?.as_ref())
    }
}
pub fn agent_mark(ui: &mut Ui<'_>, image: Option<&Bitmap>, label: &str, size: f32) -> Response {
    if let Some(bitmap) = image {
        ui.image(bitmap).size(size, size).alt(label).response()
    } else {
        ui.canvas(size, size)
            .aria_role(cpui::accesskit::Role::Image)
            .aria_label(label)
            .paint(|_| {})
    }
}

#[cfg(test)]
#[test]
fn every_agent_has_a_logo_in_one_clean_color() {
    for (label, svg) in PROFILE_LOGOS {
        let pixels = logo_pixels(svg, true, 36).expect(label);
        let mut solid = 0;
        for px in pixels.as_chunks::<4>().0 {
            if px[3] == 255 {
                solid += 1
            }
            if px[3] >= 32 {
                for c in 0..3 {
                    assert!(px[c].abs_diff(pixels[c]) <= 8, "{label}")
                }
            }
        }
        assert!(solid > 100 && solid < 36 * 36, "{label} {solid}");
    }
}

// Separate repeated commands, arc flags and exponent coordinates before rasterisation.
fn explicit_path(mut input: &str) -> Option<String> {
    use std::fmt::Write;
    let mut out = String::with_capacity(input.len());
    let mut cmd = ' ';
    while !input.trim().is_empty() {
        input = input.trim_start_matches([',', ' ', '\n', '\r', '\t']);
        if let Some(ch) = input.chars().next().filter(char::is_ascii_alphabetic) {
            cmd = ch;
            input = &input[1..];
        }
        let n = match cmd.to_ascii_lowercase() {
            'm' | 'l' | 't' => 2,
            'v' | 'h' => 1,
            'c' => 6,
            's' | 'q' => 4,
            'a' => 7,
            'z' => {
                out.push(cmd);
                cmd = ' ';
                continue;
            }
            _ => return None,
        };
        out.push(cmd);
        for i in 0..n {
            input = input.trim_start_matches([',', ' ', '\n', '\r', '\t']);
            let len = if matches!(cmd, 'a' | 'A') && matches!(i, 3 | 4) {
                if !input.starts_with(['0', '1']) {
                    return None;
                }
                1
            } else {
                let bytes = input.as_bytes();
                let mut at = usize::from(input.starts_with(['+', '-']));
                while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1
                }
                if bytes.get(at) == Some(&b'.') {
                    at += 1;
                    while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                        at += 1
                    }
                }
                if matches!(bytes.get(at), Some(b'e' | b'E')) {
                    at += 1;
                    at += usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));
                    while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                        at += 1
                    }
                }
                at
            };
            let number = input[..len].parse::<f32>().ok()?;
            if !number.is_finite() {
                return None;
            }
            write!(out, " {number}").ok()?;
            input = &input[len..];
        }
        cmd = match cmd {
            'm' => 'l',
            'M' => 'L',
            other => other,
        };
    }
    Some(out)
}
