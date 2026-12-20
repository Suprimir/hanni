use super::*;
use hanni_desktop::catalog::organizer::CollectionStyle;

macro_rules! symbol {
    ($name:literal,$path:literal) => {
        ($name,&rune::Icon{name:concat!("collection-",$name),view:24.,body:concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round" d=""#,$path,r#""/>"#)})
    };
}

static ICONS: &[(&str, &rune::Icon)] = &[
    ("Folder", &rune_kit::glyphs::FOLDER),
    symbol!(
        "Book",
        "M12 6Q7 3 2 5V19Q7 17 12 20Q17 17 22 19V5Q17 3 12 6V20"
    ),
    symbol!("Library", "M3 4H7V20H3ZM10 4V20M14 5L18 4L22 19L18 20Z"),
    symbol!("Bookmark", "M5 3H19V21L12 16L5 21Z"),
    symbol!(
        "Heart",
        "M12 21C8 17 2 13 2 8A5.5 5.5 0 0 1 12 5A5.5 5.5 0 0 1 22 8C22 13 16 17 12 21Z"
    ),
    symbol!(
        "Flower",
        "M12 6C16 -3 24 6 18 10C27 12 21 22 15 17C16 25 5 23 8 16C0 20 -1 9 6 10C0 4 10 -1 12 6ZM15 12A3 3 0 1 1 9 12A3 3 0 1 1 15 12Z"
    ),
    ("Star", &rune_kit::glyphs::STAR),
    symbol!("Moon", "M11 3A9 9 0 1 0 21 14A8 8 0 0 1 11 3Z"),
    symbol!("Sword", "M7 14L17 4L21 3L20 7L10 17M4 11L13 20M8 16L3 21"),
    symbol!("Crown", "M4 17L2 6L8 11L12 3L16 11L22 6L20 17ZM5 21H19"),
    symbol!(
        "Planet",
        "M20 12A8 8 0 1 1 4 12A8 8 0 1 1 20 12M17 6C29 2 19 14 7 17C0 19 0 15 5 11"
    ),
    symbol!(
        "Mountains",
        "M2 20L10 4L18 20ZM14 12L17 7L22 20H18M7 10L10 12L13 10"
    ),
    symbol!("Comics", "M3 3H21V17H12L6 21V17H3ZM6 8H18M6 12H13"),
    symbol!(
        "Music",
        "M9 17V6L20 3V14M9 17A3 3 0 1 1 3 17A3 3 0 1 1 9 17M20 14A3 3 0 1 1 14 14A3 3 0 1 1 20 14"
    ),
    symbol!("Leaf", "M5 18C-1 6 15 7 20 3C21 17 15 23 5 18ZM3 21L15 10"),
    ("Clock", &rune_kit::glyphs::CLOCK),
];

const COLORS: [(&str, u32, u32); 8] = [
    ("Neutral", 0x555950, 0xc3c6bf),
    ("Green", 0x14754f, 0x78dbab),
    ("Blue", 0x2865b1, 0x83bbff),
    ("Violet", 0x7647b1, 0xc6a7ff),
    ("Pink", 0xb43878, 0xff99c5),
    ("Red", 0xb23d38, 0xff9086),
    ("Orange", 0xae5417, 0xffab70),
    ("Gold", 0x906a0b, 0xefd06b),
];

fn tint(name: &str, p: Theme) -> Color {
    let (_, light, dark) = COLORS.iter().find(|c| c.0 == name).unwrap_or(&COLORS[0]);
    Color::srgb(if p.dark { *dark } else { *light })
}
fn render(style: &CollectionStyle, p: Theme, size: f32) -> El {
    let icon = ICONS
        .iter()
        .find(|i| i.0 == style.icon)
        .unwrap_or(&ICONS[0])
        .1;
    rune::icon(icon, size).color(tint(&style.color, p))
}
pub(in crate::view) fn badge(s: &State, name: &str, p: Theme, size: f32) -> El {
    render(&style(s, name), p, size)
}
pub(super) fn style(s: &State, name: &str) -> CollectionStyle {
    s.profiles
        .get(&fold(name))
        .map(|p| p.style.clone())
        .unwrap_or_default()
}
fn update(s: &mut State, f: impl FnOnce(&mut CollectionStyle)) {
    if let Some(d) = &mut s.collection_dialog
        && !d.saving
        && let CollectionAction::Create(_, style) | CollectionAction::Edit(_, style) = &mut d.action
    {
        f(style)
    }
}
pub(super) fn toggle(style: &CollectionStyle, p: Theme) -> El {
    button("collection-icon", "Choose icon and color", p, |s, _| {
        if let Some(d) = &mut s.collection_dialog {
            d.picking = !d.picking;
        }
    })
    .help("Choose icon and color")
    .border(1., p.line)
    .w(42.)
    .child(render(style, p, 20.))
}
fn choice(
    key: String,
    name: &'static str,
    active: bool,
    p: Theme,
    child: El,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut b = button("collection-choice", name, p, f)
        .key(key)
        .help(name)
        .px(0.)
        .min_w(0.)
        .grow(1.)
        .child(child);
    if active {
        b = b
            .fill(p.selected)
            .border(1.5, p.accent)
            .label(format!("{name}, selected"));
    }
    b
}
pub(super) fn picker(style: &CollectionStyle, p: Theme) -> El {
    let mut body = col().w_full().gap(5.).child(
        row()
            .center_y()
            .child(label("Icon", 14., p.soft))
            .child(el().grow(1.))
            .child(action("collection-reset", "Restore default", p, |s, _| {
                update(s, |a| *a = Default::default())
            })),
    );
    for group in ICONS.chunks(8) {
        let mut line = row().w_full().gap(4.);
        for &(name, icon) in group {
            line = line.child(choice(
                format!("icon-{name}"),
                name,
                style.icon == name || (style.icon.is_empty() && name == "Folder"),
                p,
                rune::icon(icon, 19.).color(tint(&style.color, p)),
                move |s, _| update(s, |a| a.icon = name.into()),
            ));
        }
        body = body.child(line);
    }
    let mut line = row().w_full().gap(4.);
    for (name, ..) in COLORS {
        line = line.child(choice(
            format!("color-{name}"),
            name,
            style.color == name || (style.color.is_empty() && name == "Neutral"),
            p,
            el().w(18.).h(18.).radius(9.).fill(tint(name, p)),
            move |s, _| update(s, |a| a.color = name.into()),
        ));
    }
    body.child(label("Color", 14., p.soft)).child(line)
}
