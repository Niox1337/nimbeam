use crate::view::{
    settings_sections::switch_row,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Color, Rect, Sizing, Ui, accesskit::Role};
use qrcodegen::{QrCode, QrCodeEcc};

/// The phones that may connect, with a row to add one.
pub fn phone_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let on = s.settings.prefs.phones;
    if switch_row(ui, look, "Let paired devices connect", on).changed() {
        s.send(Msg::Phones(PhonesMsg::Turn))
    }
    for (i, phone) in s.phones.list.iter().enumerate() {
        ui.key(&phone.key, |ui| {
            let row = ui.row().w_fill().h(40).px(8).gap(10).items_center();
            row.children(|ui| {
                let mark = match phone.kind.as_str() {
                    "web" => "globe",
                    "desktop" => "desktop",
                    _ => "iphone",
                };
                symbol(ui, look, mark, 15., SOFT);
                caption(ui, look, &phone.name, 13., Face::Regular, INK).w_fill();
                if s.phones.online.contains(&phone.key) {
                    dot(ui, look, DONE, 7.);
                    caption(ui, look, "Connected", 12., Face::Regular, SOFT);
                } else {
                    let seen = if phone.seen_ms == 0 {
                        "Not connected".into()
                    } else {
                        last_seen(phone, s.now_ms)
                    };
                    caption(ui, look, &seen, 12., Face::Regular, FAINT);
                }
                let r = icon_button(ui, look, "trash", &format!("Remove {}", phone.name));
                on_click(s, r, PhonesMsg::Remove(i));
            });
        });
    }
    on_click(s, add_item(ui, look, "Add device"), PhonesMsg::Add);
    if !s.phones.problem.is_empty() {
        ui.row().w_fill().px(8).pt(6).children(|ui| {
            ink(
                ui,
                look,
                &s.phones.problem,
                12.,
                Face::Regular,
                FAULT,
                false,
            )
            .w_fill();
        });
    }
    menu_rule(ui, look);
    computers(ui, s, look);
    if s.phones.adding {
        code_popup(ui, s, look)
    }
    if let Some(link) = &s.remotes.adding {
        link_popup(ui, s, look, link)
    }
}

/// The computers that this one controls, with a row to add one.
fn computers(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.row().w_fill().px(8).pt(6).pb(4).children(|ui| {
        let text = "Computers to control";
        caption(ui, look, text, 12., Face::Medium, SOFT).aria_role(Role::Heading);
    });
    for (i, remote) in s.remotes.list.iter().enumerate() {
        ui.key(("computer", &remote.computer), |ui| {
            let row = ui.row().w_fill().h(40).px(8).gap(10).items_center();
            row.children(|ui| {
                symbol(ui, look, "desktop", 15., SOFT);
                caption(ui, look, &remote.name, 13., Face::Regular, INK).w_fill();
                if remote.session.up() {
                    dot(ui, look, DONE, 7.);
                    caption(ui, look, "Connected", 12., Face::Regular, SOFT);
                } else {
                    let text = remote.session.mismatch.unwrap_or("Not connected");
                    caption(ui, look, text, 12., Face::Regular, FAINT);
                }
                let r = icon_button(ui, look, "trash", &format!("Remove {}", remote.name));
                on(s, r, || Msg::Remotes(RemotesMsg::Forget(i)))
            })
        })
    }
    let r = add_item(ui, look, "Add computer");
    on(s, r, || Msg::Remotes(RemotesMsg::Add))
}

/// The field for the link of another computer.
fn link_popup(ui: &mut Ui<'_>, s: &State, look: &Look, link: &str) {
    let (w, h) = ui.window_size();
    let width = 420.;
    behind(ui, s, look);
    popup(ui, look, (w - width) / 2., h / 4., width, false, |ui| {
        ui.column().w_fill().p(12).gap(12).children(|ui| {
            caption(ui, look, "Add computer", 14., Face::Semibold, INK).aria_role(Role::Heading);
            let hint = "On the other computer: Settings, Devices, Add device, Copy link.";
            ink(ui, look, hint, 12.5, Face::Regular, SOFT, false).w_fill();
            let r = text_box(ui, look, "Link", link, 1, |text| {
                s.send(Msg::Remotes(RemotesMsg::Link(text)))
            });
            if ui.local_mut("begin", || true, std::mem::take) {
                ui.focus(&r)
            }
            let ready = !link.trim().is_empty() && !s.remotes.pairing;
            if ready && r.submitted() {
                s.send(Msg::Remotes(RemotesMsg::Pair))
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let problem = s.remotes.problem;
                ink(ui, look, problem, 12., Face::Regular, FAULT, false).w(Sizing::FILL);
                if s.remotes.pairing {
                    spinner(ui, look, 14., SOFT, "Connecting")
                }
                on(s, chip(ui, look, "Cancel", |_| {}), || Msg::Dismiss);
                let tone = if ready { INK } else { OFF };
                let r = main_button(ui, look, "Connect", tone);
                if ready {
                    on(s, r, || Msg::Remotes(RemotesMsg::Pair))
                }
            })
        })
    });
}

fn on_click(s: &State, r: cpui::Response, msg: PhonesMsg) {
    on(s, r, || Msg::Phones(msg))
}

/// The code that a phone scans to pair.
fn code_popup(ui: &mut Ui<'_>, s: &State, look: &Look) {
    const SIDE: f32 = 232.;
    let (w, h) = ui.window_size();
    let width = SIDE + 48.;
    behind(ui, s, look);
    let top = ((h - 380.) / 2.).max(MENU_TOP);
    popup(ui, look, (w - width) / 2., top, width, false, |ui| {
        ui.column()
            .w_fill()
            .p(16)
            .gap(10)
            .items_center()
            .children(|ui| {
                caption(ui, look, "Add device", 14., Face::Semibold, INK).aria_role(Role::Heading);
                let code = QrCode::encode_text(&s.phones.link, QrCodeEcc::Low).ok();
                let code = code.filter(|_| !s.phones.link.is_empty());
                // Cameras expect dark squares on light paper in every theme.
                let paper = ui
                    .column()
                    .size(SIDE, SIDE)
                    .center()
                    .rounded(look.radius(10.));
                paper.bg(Color::hex(0xffffff)).children(|ui| {
                    let Some(code) = code else { return };
                    let step = ((SIDE - 24.) * ui.scale_factor() / code.size() as f32).floor();
                    let step = step / ui.scale_factor();
                    let side = step * code.size() as f32;
                    let canvas = ui.canvas(side, side).aria_role(Role::Image);
                    canvas.aria_label("Pairing code").paint(move |p| {
                        let n = code.size();
                        for y in 0..n {
                            let mut x = 0;
                            while x < n {
                                let start = x;
                                while x < n && code.get_module(x, y) {
                                    x += 1
                                }
                                if x > start {
                                    let at = Rect::new(
                                        start as f32 * step,
                                        y as f32 * step,
                                        (x - start) as f32 * step,
                                        step,
                                    );
                                    p.rect(at, Color::hex(0x15171c))
                                }
                                x += 1
                            }
                        }
                    });
                });
                let text = "Scan with a phone, or copy the link to another computer.";
                let safety = "Pair only on a network you trust.";
                ui.column().w_fill().gap(4).children(|ui| {
                    for (text, tone) in [(text, SOFT), (safety, INK)] {
                        ink(ui, look, text, 12.5, Face::Regular, tone, false)
                            .w_fill()
                            .text_align(cpui::Align::Center);
                    }
                });
                ui.row().w_fill().gap(8).justify_center().children(|ui| {
                    let r = chip(ui, look, "Copy link", |ui| {
                        symbol(ui, look, "doc.on.doc", 13., SOFT)
                    });
                    on_click(s, r, PhonesMsg::CopyLink);
                    on(s, chip(ui, look, "Cancel", |_| {}), || Msg::Dismiss);
                });
            });
    });
}
