//! The links of a reader page, and the question before one opens the browser.
use super::*;
use crate::{
    links::{Address, Link, Target, short},
    publisher::Layout,
};

/// While the page changes, the links are still those of the last one.
fn current(l: &Layout) -> &[Link] {
    if l.motion.is_some() || l.frame != l.size {
        return &[];
    }
    &l.page_links
}

/// Behind the page, so that the keyboard and screen readers reach each link. The page itself
/// answers to the pointer, since dragging from a link selects text.
pub(super) fn targets(l: &Layout) -> impl Iterator<Item = El> {
    current(l).iter().enumerate().filter_map(|(i, link)| {
        let &[x, y, w, h] = link.boxes.first()?;
        let hint = link.hint();
        Some(
            el().key(format!("link-{i}"))
                .absolute(x, y)
                .size(w, h)
                .role("link")
                .label(if link.text.is_empty() {
                    hint
                } else if matches!(link.target, Target::Chapter { .. }) {
                    link.text.clone()
                } else {
                    format!("{} · {hint}", link.text)
                })
                .focusable(true)
                .no_focus_ring()
                .press_on_return()
                .on_press(move |s: &mut State, tx: &mut Tx| s.press_link(i, tx)),
        )
    })
}

/// The color of the link under the pointer, and the ring of the one with the focus.
pub(super) fn marks(l: &Layout, p: Theme) -> Vec<El> {
    let mut marks = vec![];
    for (i, link) in current(l).iter().enumerate() {
        let over = l.over_link == Some(i) && !l.tools.dragging && !l.tools.popup;
        for &[x, y, w, h] in &link.boxes {
            let mark = el().absolute(x, y).size(w, h).radius(2.);
            marks.push(
                if over {
                    mark.fill(p.accent.alpha(0.16))
                } else {
                    mark
                }
                .focus_ring_for(format!("link-{i}"), 2., 1., p.focus),
            );
        }
    }
    marks
}

/// Where the link under the pointer goes.
pub(super) fn destination(l: &Layout, p: Theme) -> Option<El> {
    if l.tools.dragging || l.tools.popup || l.address.is_some() {
        return None;
    }
    let hint = l.page_links.get(l.over_link?)?.hint();
    let [w, h] = l.size.map(|v| v as f32);
    Some(
        row()
            .key("link-destination")
            .a11y_hidden()
            .absolute(0., h - 34.)
            .w(w)
            .px(8.)
            .child(
                row()
                    .h(26.)
                    .px(10.)
                    .min_w(0.)
                    .shrink()
                    .center()
                    .radius(6.)
                    .fill(p.pane)
                    .border(1., p.line)
                    .child(label(hint, 13., p.ink).min_w(0.).shrink()),
            ),
    )
}

pub(super) fn question(l: &Layout, address: &Address, p: Theme) -> El {
    let [w, h] = l.size.map(|v| v as f32);
    let title = if address.mail {
        format!("Write to {}?", address.to)
    } else {
        format!("Open {}?", address.to)
    };
    let url = address.url.clone();
    let card = col()
        .key("address-question")
        .role("dialog")
        .label(title.clone())
        .w((w - 24.).min(460.))
        .padding(16.)
        .gap(10.)
        .radius(10.)
        .fill(p.pane)
        .border(1., p.soft)
        // A press between its buttons is not for the page.
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            text(title)
                .font(TextStyle::new(17., 600.))
                .color(p.ink)
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            text(short(&address.url))
                .font(TextStyle::new(14., 450.))
                .color(p.soft)
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            row()
                .w_full()
                .gap(6.)
                .center_y()
                .child(primary(
                    "open-address",
                    if address.mail {
                        "Open mail app"
                    } else {
                        "Open browser"
                    },
                    p,
                    State::open_address,
                ))
                .child(action("copy-address", "Copy", p, move |s, tx| {
                    tx.copy(url.clone());
                    tx.announce("Address copied", rune::LiveRegion::Polite);
                    s.close_page_menu(tx);
                }))
                .child(action("keep-reading", "Cancel", p, State::close_page_menu)),
        );
    // On the other half of the page, so it does not cover the link.
    let place = col().absolute(0., 0.).size(w, h).py(16.);
    if address.y < h / 2. {
        place.justify_end()
    } else {
        place
    }
    .child(row().w_full().justify_center().child(card))
}
