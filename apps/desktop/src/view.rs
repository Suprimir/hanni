pub(crate) mod addons;
mod collections;
#[cfg(any(target_os = "linux", windows))]
mod device;
mod fixed;
mod home;
mod links;
mod options;
mod organize;
mod reader_bar;
mod reading;
pub(crate) mod removal;
mod selection;
mod studio;
mod tools;
use crate::{Filter, Job, LibraryBook, Sort, State};
use hanni_desktop::addons::SUPPORTED as OCR;
use rune::{
    Color, Cx, El, Family, FileDialogOptions, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, TextInput};
use std::{borrow::Cow, collections::BTreeMap};

#[derive(Clone, Copy)]
struct Theme {
    dark: bool,
    paper: Color,
    rail: Color,
    pane: Color,
    line: Color,
    ink: Color,
    soft: Color,
    accent: Color,
    on: Color,
    selected: Color,
    focus: Color,
    rust: Color,
}
/// Height that centers the macOS window buttons in the page headers.
#[cfg(target_os = "macos")]
pub(crate) const TITLEBAR: f32 = 56.;
const TOOLBAR: f32 = 67.;
fn palette(dark: bool) -> Theme {
    let c = |a, b| Color::srgb(if dark { b } else { a });
    Theme {
        dark,
        paper: c(0xfffefa, 0x212422),
        rail: c(0xf4f1e9, 0x191c1a),
        pane: c(0xfaf8f2, 0x262925),
        line: c(0xdfddd4, 0x41443e),
        ink: c(0x292c27, 0xf8f4e8),
        soft: c(0x626459, 0xbabeb1),
        accent: c(0x18574c, 0x9fd8bf),
        on: c(0xfffefa, 0x183129),
        selected: c(0xe1eee8, 0x30483f),
        // Between the accent and the selected fill, and at least 3:1 against every background.
        focus: c(0x2f7a69, 0x6bb096),
        rust: c(0xa24728, 0xffaf80),
    }
}
/// The look of text fields and menus.
fn kit(p: Theme) -> Kit {
    let mut kit = Kit::neutral(p.dark);
    kit.c.border_focus = p.focus;
    kit
}
/// Take back the change that `message` tells about. It goes away with the message.
fn undo_button(s: &State, message: &str, p: Theme) -> Option<El> {
    s.can_undo(message)
        .then(|| action("undo", "Undo", p, State::undo_edit).border(1., p.line))
}
fn label(v: impl Into<String>, size: f32, color: Color) -> El {
    text(v.into())
        .font(TextStyle::new(size, 450.))
        .color(color)
        .truncate()
}
fn heading(v: &str, size: f32, p: Theme) -> El {
    text(v.to_owned())
        .font(
            TextStyle::new(size, 500.)
                .family(Family::Named("Georgia, Liberation Serif, DejaVu Serif")),
        )
        .color(p.ink)
}
fn button(
    id: &'static str,
    name: &str,
    p: Theme,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(id)
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .h(36.)
        .px(10.)
        .radius(5.)
        .center()
        .hover(p.selected)
        .on_press(action)
}
fn action(id: &'static str, name: &str, p: Theme, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    button(id, name, p, f).child(label(name, 14., p.ink))
}
fn primary(
    id: &'static str,
    name: &str,
    p: Theme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    primary_button(id, name, p, f).child(label(name, 15., p.on))
}
fn primary_button(
    id: &'static str,
    name: &str,
    p: Theme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button(id, name, p, f)
        .fill(p.accent)
        // The usual ring would not show on this fill.
        .focus_ring(2., -4., p.on)
        .hover(p.accent.alpha(0.9))
}
fn add(_: &mut State, tx: &mut Tx) {
    // AppKit resolves a single extension to a UTType. The importer checks
    // the full .fb2.zip suffix and validates the book inside the archive.
    let fiction_zip = if cfg!(target_os = "macos") {
        "zip"
    } else {
        "fb2.zip"
    };
    let formats = [
        "epub",
        "pdf",
        "mobi",
        "azw3",
        "fb2",
        fiction_zip,
        "kepub",
        "html",
        "htm",
        "rtf",
        "docx",
        "txt",
        "cbz",
        "cbr",
    ];
    tx.open_files(
        FileDialogOptions {
            title: "Add books".into(),
            filters: vec![(
                "Books, comics and documents".into(),
                formats.into_iter().map(Into::into).collect(),
            )],
            add_to_recent: false,
            ..Default::default()
        },
        |s: &mut State, result, tx| match result {
            Ok(Some(files)) => s.begin(files, tx),
            Err(_) => s.status = "Could not open file picker.".into(),
            _ => {}
        },
    );
}
fn theme_icon(theme: crate::appearance::Appearance) -> &'static rune::Icon {
    use crate::appearance::Appearance;
    static AUTO: rune::Icon = rune::Icon {
        name: "hanni-theme-auto",
        view: 24.,
        body: r#"<path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20 10 10 0 1 0 0-20ZM12 4v16a8 8 0 0 0 0-16Z"/>"#,
    };
    static SUN: rune::Icon = rune::Icon {
        name: "hanni-theme-light",
        view: 24.,
        body: r#"<circle cx="12" cy="12" r="5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M12 1.5v2M12 20.5v2M1.5 12h2M20.5 12h2M4.6 4.6 6 6M18 18l1.4 1.4M4.6 19.4 6 18M18 6l1.4-1.4"/>"#,
    };
    static MOON: rune::Icon = rune::Icon {
        name: "hanni-theme-dark",
        view: 24.,
        body: r#"<path d="M10 2.4A9.8 9.8 0 1 0 21.6 14 8.5 8.5 0 0 1 10 2.4Z"/>"#,
    };
    match theme {
        Appearance::Auto => &AUTO,
        Appearance::Light => &SUN,
        Appearance::Dark => &MOON,
    }
}

fn queue_button(s: &State, p: Theme) -> El {
    use rune::{LineCap::Round, Path, Shape, canvas};
    use std::f32::consts::{FRAC_PI_2, TAU};

    let c = &s.studio;
    let (finished, total) = c.run_progress();
    let mut name = "Conversion queue".to_owned();
    let mut icon = Shape::new();
    if total == 0 {
        icon = icon.stroke_svg(
            "M5 7h1 M10 7h13 M5 14h1 M10 14h13 M5 21h1 M10 21h9",
            2.,
            Round,
            p.ink,
        );
    } else {
        name = format!("Conversion queue, {finished} of {total} finished");
        let arc = |fraction| Path::arc([14., 14.], 12., -FRAC_PI_2, TAU * fraction - FRAC_PI_2);
        icon = icon.stroke_path(&arc(1.), 2., Round, p.line);
        let color = if c.paused { p.rust } else { p.accent };
        if finished > 0 {
            icon = icon.stroke_path(&arc(finished as f32 / total as f32), 2.5, Round, color);
        }
        if c.paused {
            name.push_str(", paused");
            icon = icon.stroke_svg("M11 10v8 M17 10v8", 2.5, Round, color);
        } else {
            icon = icon.stroke_svg("M9 10h10 M9 14h10 M9 18h6", 2., Round, color);
        }
    }
    button("queue", &name, p, State::open_queue)
        .help(name)
        .w(36.)
        .px(0.)
        .child(canvas(icon).size(28., 28.))
}

/// Clear the window buttons macOS draws over a header, and let the header move the window.
/// Everywhere else, and in full screen, the header keeps its own `pad`.
fn titlebar(s: &State, bar: El, pad: f32) -> El {
    match s.window_buttons.get() {
        0. => bar.pl(pad),
        taken => bar.pl(taken + 8.).window_drag(),
    }
}
/// The same for a page without a header: an empty band above it.
fn below_titlebar(s: &State, p: Theme, page: El) -> El {
    if s.window_buttons.get() == 0. {
        return page;
    }
    col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(el().w_full().h(40.).window_drag())
        .child(row().w_full().grow(1.).min_h(0.).child(page))
}
fn search_placeholder(field_width: f32, in_collection: bool) -> &'static str {
    // The toolbar switches between icons and labels independently of the field.
    if field_width < 240. {
        "Search"
    } else if in_collection {
        "Search this collection…"
    } else {
        "Search books, authors, tags…"
    }
}

#[test]
fn search_hint_fits_the_field_in_both_library_views() {
    for width in [112., 118., 168., 198.] {
        assert_eq!(search_placeholder(width, false), "Search");
        assert_eq!(search_placeholder(width, true), "Search");
    }
    assert_eq!(
        search_placeholder(470., false),
        "Search books, authors, tags…"
    );
    assert_eq!(search_placeholder(470., true), "Search this collection…");
}

fn toolbar(s: &State, p: Theme, w: f32, rail: f32, layer: &mut Vec<El>) -> El {
    let buttons = s.window_buttons.get();
    let inset = if buttons > 0. { buttons + 8. } else { 0. };
    let available = w - rail.max(36. + inset);
    // Shorten the actions before squeezing the search field.
    let small = available < 360. + 112.;
    let search_width = (available - if small { 214. } else { 360. }).clamp(54., 470.);
    let gap = if small { 4. } else { 10. };
    let trigger = row()
        .key("conversions")
        .role("button")
        .label("Convert")
        .help("Convert")
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .h(36.)
        .px(if small { 5. } else { 10. })
        .radius(5.)
        .center()
        .fill(if s.conversion_menu.is_open() {
            p.selected
        } else {
            p.paper
        })
        .hover(p.selected)
        .child(label(if small { "⇄ ▾" } else { "Convert ▾" }, 15., p.ink));
    let mut menu = rune_kit::Menu::new("conversion-menu")
        .label("Convert")
        .trigger(trigger)
        .open_state(&s.conversion_menu, |s: &mut State| &mut s.conversion_menu)
        .standard()
        .min_width(220.)
        .item(
            rune_kit::MenuItem::new("Convert books…")
                .key("convert-books")
                .shortcut(crate::keys("Ctrl+G"))
                .disabled(s.current().is_none())
                .on_select_tx(State::start_studio),
        )
        .item(
            rune_kit::MenuItem::new("Images to CBZ…")
                .key("folder-cbz")
                .on_select_tx(studio::folder),
        );
    if OCR {
        menu = menu.item(
            rune_kit::MenuItem::new("Add-ons…")
                .key("addons")
                .on_select_tx(State::open_addons),
        );
    }
    let menu = menu
        .surface_fill(p.paper)
        .border_color(p.line)
        .build(&kit(p), layer);
    let mut bar = row()
        .w_full()
        .h(TOOLBAR)
        .center_y()
        .gap(gap)
        .pr(if small { 4. } else { 14. })
        .fill(p.paper);
    if buttons > 0. {
        bar = bar.window_drag();
    }
    if rail > 0. {
        let brand = row().w(rail).h_full().fill(p.rail).gap(10.).center_y();
        bar = bar.child(
            titlebar(s, brand, 20.)
                // The window buttons take the place of the logo.
                .children(
                    (buttons == 0.)
                        .then(|| el().size(33., 33.).pixels_fit(&s.logo, SurfaceFit::Fit)),
                )
                .child(heading("Hanni", 28., p)),
        )
    } else {
        bar = titlebar(s, bar, 0.);
        bar = bar.child(
            button("filters", "Library filters", p, |s, _| {
                s.show_filters = !s.show_filters;
                s.inspect = false
            })
            .w(36.)
            .px(0.)
            .child(label("☰", 21., p.ink)),
        )
    }
    let theme = s.appearance;
    let hint = format!(
        "Theme: {}. Switch to {}",
        theme.label(),
        theme.next().label()
    );
    let in_collection = matches!(s.filter, Filter::Collection(_));
    let search = TextInput::new(&s.search)
        .label(s.result_label(
            "search",
            if in_collection {
                "Search this collection"
            } else {
                "Search books, authors, tags…"
            },
        ))
        .placeholder(search_placeholder(search_width, in_collection))
        .width(Some(search_width))
        .on_edit(|s: &mut State| &mut s.search)
        .on_change(|s: &mut State, tx| {
            s.clear_result_label();
            s.inspect = false;
            s.show_filters = false;
            s.reset(tx)
        })
        .on_submit(|s: &mut State, tx| s.navigate(0, tx))
        .build(&kit(p))
        .key("search");
    bar.child(search)
        .child(el().grow(1.))
        .child(menu)
        .child(queue_button(s, p))
        .child(primary(
            "add",
            if small { "+ Add" } else { "+ Add books" },
            p,
            add,
        ))
        .child(
            button("theme", &hint, p, |s, tx| {
                s.appearance = s.appearance.next();
                tx.set_color_scheme(s.appearance.scheme());
                if !s.appearance.save() {
                    s.status = "Could not save theme. This change applies until you quit.".into();
                }
                tx.announce(
                    format!("Theme: {}", s.appearance.label()),
                    rune::LiveRegion::Polite,
                );
            })
            .w(36.)
            .px(0.)
            .help(hint)
            .child(rune::icon(theme_icon(theme), 21.).color(p.ink)),
        )
}
fn filters(s: &State, p: Theme, width: f32) -> El {
    let mut body = col().w_full().padding(12.).gap(3.);
    let entry = |f: Filter, n: usize| {
        let selected = s.filter == f && (f != Filter::All || s.search.text.is_empty());
        let name = f.name().to_owned();
        let collection = matches!(f, Filter::Collection(_));
        let mut item = row()
            .key(format!("filter-{name}"))
            .h(38.)
            .px(10.)
            .radius(5.)
            .center_y()
            .gap(6.)
            .role("button")
            .label(format!("{name}, {n}"))
            .focusable(true)
            .press_on_return()
            .focus_ring(2., -2., p.focus)
            .hover(p.line)
            .on_press(move |s: &mut State, tx: &mut Tx| s.show_filter(f.clone(), tx));
        if selected {
            item = item.fill(p.selected)
        }
        if collection {
            item = item.child(el().pt(2.).child(collections::badge(s, &name, p, 17.)));
        }
        item.child(
            label(name, 14., if selected { p.accent } else { p.ink })
                .grow(1.)
                .shrink()
                .min_w(0.),
        )
        .child(label(n.to_string(), 13., p.soft))
    };
    for (filter, n) in [
        (Filter::All, s.books.len()),
        (
            Filter::Reading,
            s.books.iter().filter(|b| Filter::Reading.has(b)).count(),
        ),
        (Filter::Recent, s.books.len().min(20)),
        (
            Filter::Favorites,
            s.books.iter().filter(|b| b.favorite).count(),
        ),
    ] {
        body = body.child(entry(filter, n));
    }
    body = body.child(
        action("organize", "Library tools…", p, State::organize)
            .description(crate::keys("Library tools · Ctrl O"))
            .border(1., p.line),
    );
    if !s.shelves.is_empty() {
        body = body.child(home::section(s, "Smart shelves", s.shelves.len(), p));
        let shown = !s.home.folded("Smart shelves");
        for (i, (name, q)) in s.shelves.iter().filter(|_| shown).enumerate() {
            let on = s.filter == Filter::All && s.search.text == *q;
            let q = q.clone();
            body = body.child(
                button("quick-shelf", name, p, move |s, tx| {
                    s.use_query(q.clone(), Sort::Title, tx)
                })
                .child(label(name, 14., p.ink).min_w(0.).shrink().grow(1.))
                .key(format!("Smart shelves-{i}"))
                .fill(if on { p.selected } else { p.rail })
                .on_secondary_press(home::label_menu(
                    format!("Smart shelves-{i}"),
                    "shelf",
                    name.clone(),
                )),
            );
        }
    }
    if !s.collections.is_empty() {
        body = body.child(home::section(s, "Collections", s.collections.len(), p));
        let shown = !s.home.folded("Collections");
        for (i, (name, n)) in s.collections.iter().filter(|_| shown).enumerate() {
            let old = name.clone();
            body = body.child(
                entry(Filter::Collection(name.clone()), *n)
                    .key(format!("Collections-{i}"))
                    .on_secondary_press(home::label_menu(
                        format!("Collections-{i}"),
                        "collection",
                        old,
                    )),
            );
        }
    }
    #[cfg(any(target_os = "linux", windows))]
    let reader = &s.device.usb;
    #[cfg(any(target_os = "linux", windows))]
    if *reader != crate::usb::Presence::Absent {
        body = body
            .child(el().h(12.))
            .child(el().h(1.).fill(p.line))
            .child(label("Devices", 13., p.soft).pl(10.));
        if reader.single() {
            body = body.child(
                row()
                    .pl(10.)
                    .gap(7.)
                    .center_y()
                    .child(el().size(7., 7.).radius(4.).fill(p.accent))
                    .child(label("Kindle · USB", 14., p.ink)),
            );
            body = body
                .child(action("device", "Device library", p, State::open_device))
                .child(
                    action("device-batch", "Send books…", p, State::open_batch)
                        .description(crate::keys("Send books to Kindle · Ctrl K")),
                );
        } else {
            body = body.child(
                text("Multiple Kindles detected. Connect only one.".to_owned())
                    .font(TextStyle::new(14., 450.))
                    .color(p.soft)
                    .px(10.)
                    .w_full()
                    .wrap_anywhere(),
            );
        }
    }
    let mut authors = BTreeMap::new();
    for b in s.books.iter().filter(|b| !b.author.is_empty()) {
        *authors.entry(b.author.clone()).or_default() += 1
    }
    let details = || s.books.iter().map(|b| &b.details);
    let series = home::count(details().map(|d| d.series.as_str()));
    let tags = home::count(details().flat_map(|d| &d.tags).map(String::as_str));
    for (name, kind, values, filter) in [
        (
            "Series",
            Some("series"),
            series,
            Filter::Series as fn(String) -> Filter,
        ),
        (
            "Authors",
            None,
            authors.into_iter().collect(),
            Filter::Author,
        ),
        ("Tags", Some("tag"), tags, Filter::Tag),
    ] {
        if values.is_empty() {
            continue;
        }
        body = body.child(home::section(s, name, values.len(), p));
        if !s.home.folded(name) {
            for (i, (value, n)) in values.into_iter().enumerate() {
                let key = format!("{name}-{i}");
                let mut item = entry(filter(value.clone()), n).key(key.clone());
                if let Some(kind) = kind {
                    item = item.on_secondary_press(home::label_menu(key, kind, value));
                }
                body = body.child(item);
            }
        }
    }
    col()
        .key("navigation")
        .w(width)
        .h_full()
        .fill(p.rail)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
}
fn cover(s: &State, b: &LibraryBook, w: f32, p: Theme) -> El {
    let frame = el().size(w, w * 1.5).radius(2.);
    match s.cover(&b.id) {
        Some(image) => frame.pixels_fit(image, SurfaceFit::Fit),
        None => frame.fill(p.pane).border(1., p.line).center().child(label(
            b.title.chars().next().unwrap_or('?').to_string(),
            w * 0.44,
            p.accent,
        )),
    }
}
/// The cover of a tile. Whatever its shape, it stands on the title and starts where it starts.
fn tile_cover(s: &State, b: &LibraryBook, w: f32, p: Theme) -> El {
    let h = w * 1.5;
    let art = match s.cover(&b.id) {
        Some(image) => {
            let (iw, ih) = image.size();
            let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
            let scale = (w / iw).min(h / ih);
            el().size(iw * scale, ih * scale)
                .radius(3.)
                .pixels_fit(image, SurfaceFit::Fit)
        }
        None => cover(s, b, w, p),
    };
    col().size(w, h).child(el().grow(1.)).child(art)
}

/// Space around the cover and text of a tile. It lines them up with the page's heading.
const TILE: f32 = 14.;
fn tile_height(w: f32) -> f32 {
    ((w - TILE * 2.) * 1.5 + TILE * 2. + 52.).floor()
}

fn author(b: &LibraryBook) -> &str {
    if b.author.is_empty() {
        "Unknown author"
    } else {
        &b.author
    }
}
fn year(s: &State, b: &LibraryBook) -> String {
    if !b.details.year.is_empty() {
        return b.details.year.clone();
    }
    s.years.get(&b.id).map_or("—".into(), u16::to_string)
}
fn book_options(s: &State, p: Theme, layer: &mut Vec<El>) -> El {
    book_actions(more_menu(s, p), p).build(&kit(p), layer)
}
/// The menu of the ⋯ button.
fn more_menu(s: &State, p: Theme) -> rune_kit::Menu {
    use rune_kit::{Menu, Placement};
    let mut trigger = row()
        .key("book-more")
        .role("button")
        .label("More options")
        .help("More options")
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .size(36., 36.)
        .center()
        .gap(3.)
        .border(1., p.line)
        .radius(5.)
        .hover(p.selected);
    if s.book_menu.is_open() {
        trigger = trigger.fill(p.selected);
    }
    for _ in 0..3 {
        trigger = trigger.child(el().size(4., 4.).radius(2.).fill(p.ink));
    }
    Menu::new("book-options")
        .label("More options")
        .trigger(trigger)
        .open_state(&s.book_menu, |s: &mut State| &mut s.book_menu)
        .placement(Placement::BottomEnd)
}

#[cfg(any(target_os = "linux", windows))]
fn can_send_to_kindle(s: &State, b: &LibraryBook) -> bool {
    s.device.usb.single()
        && (matches!(b.format.as_str(), "txt" | "epub") || b.kindle_format().is_some())
}

fn toggle_favorite(s: &mut State, _: &mut Tx) {
    if let Some(b) = s.current() {
        s.send(Job::Favorite(b.id.clone(), !b.favorite))
    }
}

fn book_context(s: &State, p: Theme, layer: &mut Vec<El>) {
    use rune_kit::{Menu, MenuItem};
    let Some(b) = s.current() else { return };
    if s.marked.contains(&b.id) {
        return selection::context(s, p, layer);
    }
    let (x, y) = s.context_point;
    let mut menu = Menu::new("book-context")
        .label(&b.title)
        .at(x, y)
        .focus_return(&b.id)
        .open_state(&s.book_context, |s: &mut State| &mut s.book_context);
    if !b.format.is_empty() {
        menu = menu.item(
            MenuItem::new("Read in Hanni")
                .key("context-read")
                .on_select_tx(State::start_reading),
        );
    }
    menu = menu.item(
        MenuItem::new(if b.favorite {
            "Remove from favorites"
        } else {
            "Add to favorites"
        })
        .key("context-favorite")
        .on_select_tx(toggle_favorite),
    );
    #[cfg(any(target_os = "linux", windows))]
    if can_send_to_kindle(s, b) {
        menu = menu.item(
            MenuItem::new("Send to Kindle…")
                .key("context-kindle")
                .on_select_tx(State::start_kindle),
        );
    }
    menu = menu
        .item(home::status_menu(&[b]))
        .item(collections::submenu(s, &[b], p));
    if let Some(item) = collections::leave(s, vec![b.id.clone()]) {
        menu = menu.item(item);
    }
    let id = b.id.clone();
    menu = menu.item(
        MenuItem::new("Select")
            .key("context-select")
            .icon(&rune_kit::glyphs::CHECK)
            .help(crate::keys(
                "Select more books to act on all of them · Ctrl click",
            ))
            .on_select_tx(move |s: &mut State, tx| {
                if !s.marked.contains(&id) {
                    s.mark(id.clone(), tx)
                }
            }),
    );
    book_actions(menu.separator(), p).build_overlay(&kit(p), layer);
}

static EDIT: rune::Icon = rune::Icon {
    name: "hanni-edit",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M4 16 16 4a2.83 2.83 0 0 1 4 4L8 20l-5 1zM14 6l4 4"/>"#,
};

static CONVERT: rune::Icon = rune::Icon {
    name: "hanni-convert",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M4 7h16l-4-4m4 14H4l4 4"/>"#,
};
static EXPORT: rune::Icon = rune::Icon {
    name: "hanni-export",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M12 15V3m-5 5 5-5 5 5M4 14v6h16v-6"/>"#,
};
static TRASH: rune::Icon = rune::Icon {
    name: "hanni-trash",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5m4-5v5"/>"#,
};

fn book_actions(menu: rune_kit::Menu, p: Theme) -> rune_kit::Menu {
    use rune_kit::{MenuItem, glyphs};
    menu.standard()
        .min_width(246.)
        .surface_fill(p.paper)
        .border_color(p.line)
        .item(
            MenuItem::new("Convert & manage formats…")
                .key("convert")
                .icon(&CONVERT)
                .help(crate::keys(
                    "Choose source, output, profiles and batch conversions · Ctrl G",
                ))
                .on_select_tx(State::start_studio),
        )
        .item(
            MenuItem::new("Edit metadata")
                .key("edit")
                .help(crate::keys("Edit metadata · Ctrl+I"))
                .icon(&EDIT)
                .on_select_tx(State::edit_metadata),
        )
        .separator()
        .item(
            MenuItem::new("Export to folder…")
                .key("export")
                .icon(&EXPORT)
                .on_select_tx(State::start_export),
        )
        .item(
            MenuItem::new("Show library copy")
                .key("reveal")
                .icon(&glyphs::FOLDER)
                .on_select(|s: &mut State| {
                    if let Some(id) = &s.selected {
                        s.send(Job::Reveal(id.clone()))
                    }
                }),
        )
        .item(
            MenuItem::new("Show original")
                .key("original")
                .icon(&glyphs::FOLDER_OPEN)
                .on_select(|s: &mut State| {
                    if let Some(id) = &s.selected {
                        s.send(Job::Original(id.clone()))
                    }
                }),
        )
        .separator()
        .item(
            MenuItem::new("Remove from library…")
                .key("remove-book")
                .icon(&TRASH)
                .on_select_tx(State::start_removal),
        )
}

fn details(s: &State, p: Theme, width: f32, layer: &mut Vec<El>) -> El {
    if !s.marked.is_empty() && !s.compact.get() {
        return selection::pane(s, p, width);
    }
    let mut top = row().center_y().h(56.).gap(6.);
    if s.compact.get() {
        top = top.child(
            action("back", "Back", p, |s, tx| {
                tx.instant();
                s.inspect = false;
                s.navigate(0, tx)
            })
            .label(s.result_label("back", "Back")),
        )
    }
    top = top
        .child(label("Book details", 14., p.ink))
        .child(el().grow(1.));
    let pane = col()
        .key("details")
        .w(width)
        .h_full()
        .fill(p.pane)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    let mut body = col().w_full().px(21.).pb(24.).gap(12.);
    let Some(b) = s.current() else {
        return pane.child(body.child(top));
    };
    let fav = b.favorite;
    top = top.child(
        button(
            "favorite",
            if fav {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
            p,
            toggle_favorite,
        )
        .child(label(if fav { "♥" } else { "♡" }, 23., p.rust)),
    );
    body = body
        .child(top)
        .child(
            row()
                .center()
                .child(cover(s, b, (width * 0.62).min(186.), p)),
        )
        .child(el().h(4.));
    body = body
        .child(heading(&b.title, 24., p).wrap_anywhere().w_full())
        .child(
            text(author(b).to_owned())
                .color(p.soft)
                .wrap_anywhere()
                .w_full(),
        );
    body = organize::summary(body, b, p);
    let mut actions = row().w_full().center_y().gap(8.);
    if !b.format.is_empty() {
        actions = actions.child(
            primary("read", "Read in Hanni", p, State::start_reading)
                .grow(1.)
                .description(crate::keys("Open book in Hanni · Ctrl R")),
        );
    } else {
        actions = actions.child(el().grow(1.));
    }
    body = body.child(actions.child(book_options(s, p, layer)));
    #[cfg(any(target_os = "linux", windows))]
    if can_send_to_kindle(s, b) {
        body = body
            .child(action("kindle", "Send to Kindle…", p, State::start_kindle).border(1., p.line));
    }
    body = body.child(el().h(1.).fill(p.line));
    for (name, value) in [("Published", year(s, b)), ("Format", b.formats())] {
        body = body.child(
            row()
                .justify_between()
                .child(label(name, 14., p.soft))
                .child(label(value, 14., p.ink)),
        )
    }
    pane.child(body)
}
fn book_option<const OUTLINE: bool>(cell: El, s: &State, i: usize, p: Theme) -> El {
    let b = &s.books[s.visible[i]];
    let id = b.id.clone();
    let selected = if s.marked.is_empty() {
        Some(&id) == s.selected.as_ref()
    } else {
        s.marked.contains(&id)
    };
    #[cfg(any(target_os = "linux", windows))]
    let indicator = if s.device.show_status && s.device.snapshot.is_some() {
        format!(", Kindle snapshot: {}", s.device.status(b))
    } else {
        String::new()
    };
    #[cfg(not(any(target_os = "linux", windows)))]
    let indicator = String::new();
    let position = i + 1;
    let total = s.visible.len();
    let favorite = if b.favorite { ", favorite" } else { "" };
    let mut name = format!("{}, {}{favorite}{indicator}", b.title, author(b));
    let cell = if OUTLINE {
        // VoiceOver reads the outline row's title but skips its native AXIndex.
        use std::fmt::Write;
        write!(name, ", {position} of {total}").unwrap();
        cell.role("treeitem").row_index(position)
    } else {
        cell.role("option")
    };
    let context_id = id.clone();
    let cell = cell
        .key(id.clone())
        .focusable(true)
        .position_in_set(position, total)
        .a11y_selected(selected)
        .on_key_preview(move |s: &mut State, e, tx| s.book_key(i, e, tx))
        .label(name)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .hover(p.pane)
        .on_press(move |s: &mut State, tx: &mut Tx| s.pick(id.clone(), tx))
        .on_secondary_press(move |s: &mut State, point, _| {
            s.pending_details = None;
            s.selected = Some(context_id.clone());
            s.context_point = (point.x, point.y);
            s.book_context.open();
        })
        .on_double_press(|s: &mut State, tx: &mut Tx| {
            s.pending_details = None;
            // Quick clicks while selecting are not meant to open a book.
            if s.marked.is_empty() && !tx.mods().cmd && !tx.mods().shift {
                s.start_reading(tx);
            }
        });
    if selected {
        cell.fill(p.selected).hover(p.selected)
    } else {
        cell
    }
}

fn item(s: &State, i: usize, w: f32, p: Theme, visual_only: bool) -> El {
    let b = &s.books[s.visible[i]];
    let mut cell = if s.grid {
        col()
            .size(w, tile_height(w))
            .padding(TILE)
            .radius(8.)
            .gap(4.)
    } else {
        row()
            .w_full()
            .h(ROW - 5.)
            .px(TILE - 4.)
            .radius(8.)
            .center_y()
            .gap(12.)
    };
    if !visual_only {
        cell = book_option::<false>(cell, s, i, p);
    }
    let title = label(&b.title, 15., p.ink).font(TextStyle::new(15., 620.));
    let by = label(author(b), 14., p.soft);
    if s.grid {
        return cell
            .child(tile_cover(s, b, w - TILE * 2., p))
            .child(el().h(4.))
            .child(
                row()
                    .w(w - TILE * 2.)
                    .center_y()
                    .gap(6.)
                    .child(title.grow(1.).shrink().min_w(0.))
                    .children(selection::tick(s, b, p)),
            )
            .child(
                row()
                    .w(w - TILE * 2.)
                    .center_y()
                    .gap(6.)
                    .child(by.grow(1.).shrink().min_w(0.))
                    .children(b.favorite.then(|| label("♥", 15., p.rust))),
            );
    }
    let columns = Columns::new(s, w);
    let mut info = col().grow(1.).shrink().min_w(0.).gap(3.).child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(title.shrink().min_w(0.))
            .children(selection::tick(s, b, p)),
    );
    let under = if columns.author.is_none() {
        author(b).to_owned()
    } else {
        organize::series_and_status(b)
    };
    if !under.is_empty() {
        info = info.child(label(under, 13., p.soft))
    }
    cell = cell.child(cover(s, b, 42., p)).child(info);
    if let Some(w) = columns.author {
        cell = cell.child(by.w(w))
    }
    #[cfg(any(target_os = "linux", windows))]
    if let Some(w) = columns.kindle {
        cell = cell.child(label(s.device.status(b), 13., p.accent).w(w))
    }
    if let Some(w) = columns.year {
        cell = cell.child(label(year(s, b), 14., p.soft).w(w))
    }
    if let Some(w) = columns.format {
        cell = cell.child(label(b.formats(), 14., p.soft).w(w))
    }
    let heart = label(if b.favorite { "♥" } else { "" }, 16., p.rust).w(HEART);
    col()
        .w_full()
        .h(ROW)
        .px(4.)
        .child(el().h(2.))
        .child(cell.child(heart))
        .child(el().h(2.))
        .child(
            el().px(TILE - 4.)
                .w_full()
                .child(el().w_full().h(1.).fill(p.line)),
        )
}

const ROW: f32 = 76.;
const HEART: f32 = 18.;
/// Widths of the columns that fit in the list, shared by their names and the rows.
struct Columns {
    author: Option<f32>,
    kindle: Option<f32>,
    year: Option<f32>,
    format: Option<f32>,
}
impl Columns {
    fn new(s: &State, w: f32) -> Self {
        #[cfg(any(target_os = "linux", windows))]
        let kindle = s.device.show_status && s.device.snapshot.is_some();
        #[cfg(not(any(target_os = "linux", windows)))]
        let kindle = {
            let _ = s;
            false
        };
        Self {
            author: (w >= 550.).then_some(w * 0.26),
            kindle: (kindle && w >= 420.).then_some(90.),
            year: (w >= 410.).then_some(52.),
            format: (w >= 680.).then_some(104.),
        }
    }
}
fn center<const FULL_LIST: bool>(s: &State, p: Theme, w: f32, h: f32, layer: &mut Vec<El>) -> El {
    let caption = if s.filter == Filter::All && !s.search.text.is_empty() {
        s.shelves
            .iter()
            .find(|(_, q)| q == &s.search.text)
            .map(|(n, _)| n.as_str())
            .unwrap_or("Search results")
    } else {
        s.filter.name()
    };
    let mut head = row().h(65.).center_y().px(14.).gap(6.);
    if matches!(s.filter, Filter::Collection(_)) {
        head = head.child(
            action(
                "collection-back",
                if w >= 650. { "‹ All books" } else { "‹" },
                p,
                |s, tx| s.show_filter(Filter::All, tx),
            )
            .label("Back to All books")
            .help("Back to All books"),
        );
    }
    if let Filter::Collection(name) = &s.filter {
        head = head.child(el().pb(2.).child(collections::badge(s, name, p, 22.)));
    }
    head = head.child(
        heading(caption, if w < 500. { 21. } else { 26. }, p)
            .truncate()
            .shrink()
            .min_w(0.),
    );
    if w >= 550. {
        head = head.child(label(format!("  {}", s.count_label()), 14., p.soft))
    }
    let query = &s.search.text;
    if s.filter == Filter::All
        && w >= 700.
        && !query.trim().is_empty()
        && !s.shelves.iter().any(|(_, q)| q == query)
    {
        head = head.child(
            action("save-search", "Save search…", p, |s, tx| {
                s.edit_shelf(String::new(), s.search.text.clone(), tx)
            })
            .description("Save this search as a smart shelf")
            .border(1., p.line),
        );
    }
    head = head
        .child(el().grow(1.))
        .child(home::sort_menu(s, p, w, layer));
    for (id, grid) in [("List", false), ("Covers", true)] {
        let mut btn = action(id, id, p, move |s, tx| {
            tx.instant();
            s.grid = grid;
            s.keep_home();
            s.navigate(0, tx)
        })
        .a11y_selected(grid == s.grid);
        if grid == s.grid {
            btn = btn.fill(p.selected)
        }
        head = head.child(btn);
    }
    if !s.compact.get() {
        head = head.child(action("pane", "Details", p, |s, _| {
            s.hide_details = !s.hide_details;
            s.keep_home();
        }))
    }
    if !s.marked.is_empty() {
        head = selection::bar(s, p, w, layer);
    }
    let mut middle = col().w(w).h_full().child(head);
    let mut resume = home::resume(s, p, w);
    let rule = || {
        el().px(TILE)
            .w_full()
            .child(el().w_full().h(1.).fill(p.line))
    };
    if !s.grid {
        // The column names stay above the rows, so here the books in progress do not scroll.
        if let Some(cards) = resume.take().filter(|_| h >= 620.) {
            middle = middle.child(cards).child(rule());
        }
        let sort = |id, name: &str, order: Sort| {
            let on = order == s.order;
            let mut name = name.to_owned();
            if on {
                name = format!("{name} {}", order.arrow(s.reverse));
            }
            button(id, &name, p, move |s, tx| {
                s.sort_by(order, on && !s.reverse, tx)
            })
            .child(label(&name, 13., if on { p.ink } else { p.soft }))
            .h(30.)
            .px(0.)
            .justify_start()
        };
        let columns = Columns::new(s, w);
        let mut header = row()
            .h(38.)
            .center_y()
            .px(TILE)
            .gap(12.)
            .child(sort("title", "Title", Sort::Title).grow(1.).min_w(0.));
        if let Some(w) = columns.author {
            header = header.child(sort("author", "Author", Sort::Author).w(w))
        }
        if let Some(w) = columns.kindle {
            header = header.child(label("On Kindle", 13., p.soft).w(w))
        }
        if let Some(w) = columns.year {
            header = header.child(sort("year", "Year", Sort::Year).w(w))
        }
        if let Some(w) = columns.format {
            header = header.child(label("Format", 13., p.soft).w(w))
        }
        middle = middle.child(header.child(el().w(HEART))).child(rule());
    }
    let mut viewport = col()
        .key("books")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    fn key(s: &State, i: usize) -> Cow<'_, str> {
        Cow::Borrowed(&s.books[s.visible[i]].id)
    }
    let n = s.visible.len();
    let cols = if s.grid {
        ((w / 150.) as usize).max(1)
    } else {
        1
    };
    s.columns.set(cols);
    let cw = (w / cols as f32).floor();
    let body = col()
        .key(if s.grid { "cover-grid" } else { "book-list" })
        .w_full();
    if let Some(cards) = resume {
        viewport = viewport.child(cards).child(rule()).child(el().h(8.));
    }
    viewport = viewport.child(if n == 0 {
        body.padding(32.)
            .child(text(home::empty(s).to_owned()).color(p.soft))
    } else {
        let (view, size) = if s.grid {
            ("Covers", (cw, tile_height(cw)))
        } else {
            ("List", (w, ROW))
        };
        let list = body
            .role(if FULL_LIST { "tree" } else { "listbox" })
            .multiselectable(true)
            .label(format!("{caption}, {view}"));
        if FULL_LIST {
            // On macOS Rune maps listbox options to static text without AXIndex.
            // A flat outline exposes selectable AXRows with explicit indices. Both
            // views follow book order, independent of how many covers fit per row.
            // Only the artwork and text in the nearby viewport need to be rendered.
            let options = list
                .absolute(0., 0.)
                .h(size.1 * n.div_ceil(cols) as f32)
                .children((0..n).map(|i| {
                    let (x, y) = ((i % cols) as f32 * size.0, (i / cols) as f32 * size.1);
                    let cell = if s.grid {
                        el().absolute(x, y).size(size.0, size.1)
                    } else {
                        el().absolute(4., y + 2.).size(size.0 - 8., ROW - 5.)
                    };
                    book_option::<true>(cell.radius(8.), s, i, p).on_focus_change(
                        |s: &mut State, focused, tx| {
                            if focused && let Some(id) = tx.focused() {
                                // Keyboard and accessibility focus follow the same book.
                                // Pointer selection (including modifier clicks) belongs to pick.
                                if tx.focus_visible() && s.selected.as_deref() != Some(id) {
                                    s.selected = Some(id.to_owned());
                                    s.pending_details = None;
                                }
                                tx.scroll_center_unless_visible_in("books", id.to_owned());
                            }
                        },
                    )
                }));
            let art = col()
                .key("book-art")
                .w_full()
                .inert()
                .a11y_hidden()
                .virtual_grid_cols(cols)
                .virtual_grid(n, size, key, move |s: &State, i| {
                    item(s, i, size.0, p, true)
                });
            col().w_full().child(options).child(art)
        } else {
            list.virtual_grid(n, size, key, move |s: &State, i| {
                item(s, i, size.0, p, false)
            })
        }
    });
    middle.child(viewport)
}
#[cfg(any(target_os = "linux", windows))]
fn kindle(k: &crate::kindle::Transfer, p: Theme, width: f32) -> El {
    use crate::kindle::Phase;
    let w = (width - 36.).clamp(200., 590.);
    let line = |v: String| {
        text(v)
            .w_full()
            .wrap_anywhere()
            .font(TextStyle::new(15., 450.))
            .color(p.ink)
    };
    let mut body = col()
        .w(w)
        .py(28.)
        .gap(14.)
        .child(heading("Send to Kindle", 26., p))
        .child(line(k.book.title.clone()))
        .child(el().h(1.).fill(p.line));
    let back = |msg: &str| {
        action("kindle-close", "Back to library", p, State::close_kindle)
            .description(msg.to_owned())
    };
    if k.book.kindle_format().is_none() {
        let msg = "This book has no AZW3 copy. Create one in Formats before sending it to Kindle.";
        body = body.child(line(msg.into())).child(back(msg));
    } else {
        let ext = k.book.kindle_format().unwrap();
        match &k.phase {
            Phase::Checking => body = body.child(line("Looking for a Kindle over USB…".into())),
            Phase::Sending => {
                body = body.child(line(
                    "Sending and verifying… Keep the Kindle connected.".into(),
                ))
            }
            Phase::Mounted(_) => {
                body = body
                    .child(line(crate::kindle::MOUNTED.into()))
                    .child(primary(
                        "kindle-retry",
                        "Connect to Kindle",
                        p,
                        State::check_kindle,
                    ))
                    .child(action("kindle-close", "Cancel", p, State::close_kindle));
            }
            Phase::Failed(error) => {
                body = body
                    .child(line(error.clone()))
                    .child(
                        primary("kindle-retry", "Check again", p, State::check_kindle)
                            .description(error.clone()),
                    )
                    .child(back(""));
            }
            Phase::Ready { free, .. } => {
                let info = format!(
                    "Kindle connected via USB · {:.2} GB free",
                    *free as f64 / 1e9
                );
                let reason = if ext == "azw3" {
                    "AZW3 is the Kindle copy. Your original file stays in your library."
                } else {
                    "TXT opens directly on Kindle. No conversion or Amazon account is needed for this copy."
                };
                let dest = format!("documents/{}.{ext}", k.name.text);
                body=body.child(line(info.clone())).child(line(reason.into()))
                    .child(label("Filename without extension",14.,p.soft))
                    .child(TextInput::new(&k.name).label("Kindle filename without extension").width(Some(w))
                        .on_edit(|s:&mut State|&mut s.kindle.as_mut().unwrap().name)
                        .build(&kit(p)).key("kindle-name").description(format!("{info}. {reason}")))
                    .child(line(format!("{dest}  ·  {} bytes",k.book.kindle_size())))
                    .child(line(if cfg!(windows) {
                        "Keep USB connected until verification finishes. Retrying preserves incomplete copies."
                    } else {
                        "Keep USB connected until verification finishes. Retrying replaces a verified partial copy of this book."
                    }.into()))
                    .child(primary("kindle-send","Send and verify",p,State::send_kindle).description(dest))
                    .child(action("kindle-close","Cancel",p,State::close_kindle));
            }
            Phase::Verified {
                hash,
                existing,
                cover,
            } => {
                let status = if *existing {
                    "Identical copy already on Kindle"
                } else {
                    "Kindle copy verified"
                };
                let note = match cover {
                    Some(true) => " Cover thumbnail verified.",
                    Some(false) => {
                        " Cover thumbnail not verified. Retry the same filename to check it."
                    }
                    None => "",
                };
                let summary = format!(
                    "{status}.{note} Disconnect USB and check the Kindle library for {}.{ext}.",
                    k.name.text
                );
                body = body
                    .child(line(summary.clone()))
                    .child(label("SHA-256", 14., p.soft))
                    .child(line(hash.clone()))
                    .child(
                        primary("kindle-close", "Done", p, State::close_kindle)
                            .description(summary),
                    );
            }
        }
    }
    col()
        .key("kindle-pane")
        .w_full()
        .h_full()
        .fill(p.paper)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}

fn choose_folder(_: &mut State, tx: &mut Tx) {
    tx.open_folder(
        FileDialogOptions {
            title: "Export to folder".into(),
            add_to_recent: false,
            ..Default::default()
        },
        |s: &mut State, result, tx| {
            let Some(e) = s.export.as_mut() else { return };
            match result {
                Ok(Some(path)) => {
                    e.pending = true;
                    e.folder = None;
                    e.drives.clear();
                    e.error.clear();
                    s.send(Job::InspectDestination(path));
                }
                Ok(None) => tx.focus("folder", true),
                Err(_) => {
                    e.error =
                        "Cannot open the folder chooser. Check your desktop file portal.".into();
                    tx.announce(e.error.clone(), rune::LiveRegion::Assertive);
                }
            }
            tx.instant()
        },
    )
}

fn export(e: &crate::Export, p: Theme, width: f32) -> El {
    let w = (width - 36.).clamp(200., 590.);
    let line = |v: String| {
        text(v)
            .w_full()
            .wrap_anywhere()
            .font(TextStyle::new(15., 450.))
            .color(p.ink)
    };
    let mut body = col().w(w).py(28.).gap(14.);
    if e.pending {
        body = body.child(
            line(if e.receipt.is_some() {
                "Unmounting drive…".into()
            } else {
                "Checking destinations…".into()
            })
            .live_region(rune::LiveRegion::Polite),
        );
    } else if let Some(receipt) = &e.receipt {
        let dest = e.folder.as_ref().unwrap();
        let summary = format!(
            "Verified {} bytes at {}.",
            receipt.size,
            receipt.path.display()
        );
        let next = if !e.error.is_empty() {
            e.error.as_str()
        } else if e.unmounted && dest.kobo {
            "Volume unmounted. Check My Books on the reader after disconnecting."
        } else if e.unmounted {
            "Volume unmounted. Check the reader library after disconnecting."
        } else if dest.kobo {
            "Eject the drive, then check My Books on the reader. Import is not confirmed."
        } else if dest.removable {
            "Eject the drive, then check the reader library. Import is not confirmed."
        } else {
            "This confirms the folder copy only, not import by a reader."
        };
        body = body
            .child(
                heading("Folder copy verified", 26., p)
                    .wrap_anywhere()
                    .w_full(),
            )
            .child(line(summary.clone()))
            .child(line(next.into()))
            .child(label("SHA-256", 14., p.soft))
            .child(line(receipt.sha256.clone()));
        #[cfg(target_os = "linux")]
        if dest.removable && dest.mount_root && !e.unmounted {
            body = body.child(
                action("unmount", "Unmount volume", p, |s, tx| {
                    if let Some(e) = s.export.as_mut()
                        && let Some(dest) = e.folder.clone()
                    {
                        e.pending = true;
                        s.send(Job::Unmount(dest));
                        tx.announce("Unmounting volume", rune::LiveRegion::Polite)
                    }
                })
                .border(1., p.line),
            );
        }
        body = body.child(
            primary("export-done", "Done", p, State::close_export)
                .description(format!("{summary} {next}")),
        );
    } else if e.cancel.is_some() {
        body = body
            .child(heading(
                if e.percent < 50 {
                    "Copying…"
                } else {
                    "Verifying…"
                },
                26.,
                p,
            ))
            .child(line(format!("{}%", e.percent)))
            .child(action(
                "stop-export",
                "Cancel export",
                p,
                State::close_export,
            ));
    } else {
        let ext = if let Some((_, format, _)) = &e.chosen {
            format.as_str()
        } else if e.use_generated {
            e.book.output_format()
        } else {
            &e.book.format
        };
        let reason = if e.chosen.is_some() {
            "Export the selected converted copy."
        } else if matches!(
            ext,
            "mobi" | "azw3" | "fb2" | "fb2.zip" | "kepub" | "html" | "htm" | "rtf" | "docx"
        ) && !e.use_generated
        {
            "Copy the original file without changing it."
        } else if ext == "azw3" {
            "AZW3 is the converted copy for Kindle."
        } else if matches!(ext, "cbz" | "cbr") {
            "Copy the original comic archive with all pages intact."
        } else if ext == "pdf" {
            "PDF keeps its original page layout."
        } else if ext == "epub" {
            "EPUB is available for ebook readers. No conversion needed."
        } else if e.book.generated.is_some() {
            "TXT keeps the original text for a plain text reader."
        } else {
            "TXT is ready to copy. For chapter navigation, create an EPUB first."
        };

        body = body
            .child(heading("Export to folder", 26., p))
            .child(line(e.book.title.clone()))
            .child(el().h(1.).fill(p.line))
            .child(line(reason.into()));
        if e.chosen.is_some() {
            body = body.child(label(
                format!("Selected · {}", ext.to_uppercase()),
                15.,
                p.accent,
            ));
        } else if e.book.generated.is_some() {
            body = body.child(
                action(
                    "format",
                    &format!(
                        "Use {} instead",
                        if e.use_generated {
                            &e.book.format
                        } else {
                            e.book.output_format()
                        }
                        .to_uppercase()
                    ),
                    p,
                    |s, tx| {
                        if let Some(e) = s.export.as_mut() {
                            e.use_generated = !e.use_generated;
                            e.error.clear();
                            tx.announce(
                                format!(
                                    "{} selected",
                                    if e.use_generated {
                                        e.book.output_format()
                                    } else {
                                        &e.book.format
                                    }
                                    .to_uppercase()
                                ),
                                rune::LiveRegion::Polite,
                            )
                        }
                    },
                )
                .border(1., p.line),
            )
        } else if matches!(
            ext,
            "txt"
                | "epub"
                | "mobi"
                | "azw3"
                | "fb2"
                | "fb2.zip"
                | "kepub"
                | "html"
                | "htm"
                | "rtf"
                | "docx"
        ) {
            body = body.child(
                action(
                    "convert",
                    if ext == "epub" {
                        "Convert to AZW3…"
                    } else {
                        "Convert to EPUB…"
                    },
                    p,
                    |s, _| {
                        if let Some(id) = s.selected.clone() {
                            s.send(Job::Analyze(id))
                        }
                    },
                )
                .border(1., p.line),
            );
        }
        #[cfg(target_os = "linux")]
        {
            body = body.child(
                action("drives", "Find mounted drives", p, |s, tx| {
                    if let Some(e) = s.export.as_mut() {
                        e.pending = true;
                        e.folder = None;
                        e.drives.clear();
                        e.error.clear();
                        s.send(Job::Drives);
                        tx.announce("Looking for mounted drives", rune::LiveRegion::Polite);
                    }
                })
                .description(e.error.clone())
                .border(1., p.line),
            );
            for (i, drive) in e.drives.iter().enumerate() {
                let kind = if drive.kobo {
                    "Kobo folder detected"
                } else {
                    "Removable drive"
                };
                let status = if drive.read_only {
                    "Read-only".into()
                } else {
                    format!("{:.1} MiB free", drive.available as f64 / 1048576.)
                };
                let name = format!("{}  ·  {status}", drive.path().display());
                let drive = drive.clone();
                body = body.child(label(kind, 14., p.soft)).child(
                    action("drive", &name, p, move |s, tx| {
                        if let Some(e) = s.export.as_mut() {
                            e.select(drive.clone(), tx)
                        }
                    })
                    .key(format!("drive-{i}"))
                    .description(kind)
                    .border(1., p.line),
                );
            }
        }
        body = body
            .child(
                action(
                    "folder",
                    if e.folder.is_some() {
                        "Change folder…"
                    } else {
                        "Choose folder…"
                    },
                    p,
                    choose_folder,
                )
                .description(if e.folder.is_none() && !e.error.is_empty() {
                    e.error.clone()
                } else {
                    reason.into()
                })
                .border(1., p.line),
            )
            .child(label(
                format!(
                    "Filename  ·  .{} added automatically",
                    if ext == "kepub" { "kepub.epub" } else { ext }
                ),
                14.,
                p.soft,
            ))
            .child(
                TextInput::new(&e.name)
                    .label("Filename without extension")
                    .width(Some(w))
                    .on_edit(|s: &mut State| &mut s.export.as_mut().unwrap().name)
                    .on_change(|s: &mut State, _| {
                        if let Some(e) = s.export.as_mut() {
                            e.error.clear()
                        }
                    })
                    .build(&kit(p))
                    .key("export-name"),
            );
        if let Some(folder) = &e.folder {
            let suffix = if ext == "kepub" { "kepub.epub" } else { ext };
            let target = folder.path().join(format!("{}.{suffix}", e.name.text));
            let dest = target.display().to_string();
            body = body
                .child(label("Destination", 14., p.soft))
                .child(line(dest.clone()));
            if !e.error.is_empty() {
                body = body.child(line(e.error.clone()))
            }
            let size = if let Some((_, _, size)) = &e.chosen {
                *size
            } else if e.use_generated {
                e.book.generated_size.unwrap_or(e.book.source_size)
            } else {
                e.book.source_size
            };
            let space = format!(
                "{size} bytes to copy  ·  {:.1} MiB free",
                folder.available as f64 / 1048576.
            );
            body = body.child(line(space.clone()));
            let warning = if folder.read_only {
                Some("This volume is read-only. Choose a writable folder.")
            } else if size.saturating_add(1048576) > folder.available {
                Some(
                    "Not enough space including the 1 MiB reserve. Free space and select the folder again.",
                )
            } else {
                None
            };
            if let Some(warning) = warning {
                body = body.child(line(warning.into()).live_region(rune::LiveRegion::Assertive));
            } else {
                body = body.child(
                    primary(
                        "copy-export",
                        if e.error.is_empty() {
                            "Copy and verify"
                        } else {
                            "Retry"
                        },
                        p,
                        State::copy_export,
                    )
                    .description(format!("{} {dest}. {space}", e.error)),
                );
            }
        } else if !e.error.is_empty() {
            body = body.child(line(e.error.clone()))
        }
        body = body.child(action("close-export", "Cancel", p, State::close_export));
    }
    col()
        .key("export-pane")
        .w_full()
        .h_full()
        .fill(p.paper)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}

fn conversion(c: &crate::Conversion, p: Theme, width: f32) -> El {
    use hanni_desktop::catalog::conversion::LANGUAGES;
    let line = |v: String| {
        text(v)
            .font(TextStyle::new(15., 450.))
            .color(p.ink)
            .wrap_anywhere()
            .w_full()
    };
    let azw3 = c.preview.azw3;
    let mut body = col()
        .w((width - 32.).clamp(200., 620.))
        .gap(13.)
        .py(24.)
        .child(heading(
            if azw3 {
                "EPUB to Kindle (AZW3)"
            } else if c.preview.structured_source {
                "Convert to EPUB"
            } else {
                "TXT to EPUB 3"
            },
            25.,
            p,
        ));
    if c.cancel.is_some() {
        body = body.child(line(
            if azw3 {
                "Creating AZW3…"
            } else {
                "Creating EPUB…"
            }
            .into(),
        ));
    } else if c.preview.structured_source {
        let sections = c.preview.chapters;
        body = body.child(line(format!(
            "{sections} sections. Keep the original file and add an EPUB to this edition."
        )));
        if !c.preview.sample.is_empty() {
            body = body
                .child(label("Contents preview", 14., p.soft))
                .child(line(c.preview.sample.clone()));
        }
        body = body.child(primary("create", "Create EPUB", p, State::convert));
    } else if azw3 {
        let summary = if c.preview.chapters == 0 {
            "No table of contents found. The Kindle copy may lack chapter navigation.".to_string()
        } else {
            format!("{} entries in the table of contents.", c.preview.chapters)
        };
        body=body.child(line(summary.clone()))
            .child(line("Create a separate Kindle edition with the book’s text, images and styles. Layout may vary. The original EPUB stays in your library.".into()));
        if !c.preview.sample.is_empty() {
            body = body
                .child(label("Contents preview", 14., p.soft))
                .child(line(c.preview.sample.clone()));
        }
        body = body.child(
            primary("create", "Create AZW3", p, State::convert).description(format!(
                "{summary} Keep the original EPUB. {}",
                c.preview.sample
            )),
        );
    } else {
        let settings = c.settings;
        let preview = &c.preview;
        let summary = format!(
            "{} chapter headings found. Add a reflowable EPUB to this book. Keep the TXT unchanged.",
            preview.chapters
        );
        let chapters = if settings.flat || preview.chapters == 0 {
            "Contents: title only".to_string()
        } else {
            format!("Contents: title and {} headings", preview.chapters)
        };
        let lang = format!("Book language: {}  ›", LANGUAGES[settings.language].1);
        body = body
            .child(line(summary.clone()))
            .child(
                label(
                    "Recommended for prose: detect chapters and join wrapped lines",
                    14.,
                    p.soft,
                )
                .wrap_anywhere()
                .w_full(),
            )
            .child(
                action("language", &lang, p, |s, tx| {
                    if let Some(c) = s.conversion.as_mut() {
                        c.settings.language = (c.settings.language + 1) % LANGUAGES.len();
                        tx.announce(LANGUAGES[c.settings.language].1, rune::LiveRegion::Polite)
                    }
                })
                .description(format!("{summary} Press to cycle languages."))
                .border(1., p.line),
            );
        if let Some(first) = &preview.first_heading {
            body = body.child(
                action("chapters", &chapters, p, |s, _| {
                    if let Some(c) = s.conversion.as_mut() {
                        c.settings.flat = !c.settings.flat
                    }
                })
                .border(1., p.line),
            );
            if !settings.flat {
                body = body.child(line(format!("First chapter link: {first}")))
            }
        } else {
            body = body.child(line(chapters.clone()))
        }
        let sample = preview.opening(settings);
        body = body
            .child(
                action(
                    "lines",
                    if settings.keep_lines {
                        "Keep line breaks"
                    } else {
                        "Join wrapped lines"
                    },
                    p,
                    |s, _| {
                        if let Some(c) = s.conversion.as_mut() {
                            c.settings.keep_lines = !c.settings.keep_lines
                        }
                    },
                )
                .border(1., p.line),
            )
            .child(label("Opening text", 14., p.soft))
            .child(line(sample))
            .child(
                primary("create", "Create EPUB", p, State::convert).description(format!(
                    "{chapters}. Preview: {}",
                    preview.opening(settings)
                )),
            );
    }
    body = body.child(action(
        "cancel-conversion",
        "Cancel",
        p,
        State::cancel_conversion,
    ));
    col()
        .key("conversion")
        .w_full()
        .h_full()
        .fill(p.paper)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}
fn review(s: &State, stage: &crate::Review, p: Theme, width: f32) -> El {
    use crate::Review;
    let batch = &s.batch;
    let index = batch.added + batch.skipped + 1;
    let total = index + batch.files.len() - 1;
    let w = (width - 32.).clamp(200., 640.);
    let line = |value: String| {
        text(value)
            .font(TextStyle::new(15., 450.))
            .color(p.ink)
            .w_full()
            .wrap_anywhere()
    };
    let mut body = col().w(w).gap(13.).py(26.).child(label(
        format!("Add books    ·    {index} of {total}"),
        14.,
        p.soft,
    ));
    let mut buttons = if w < 395. { col() } else { row() }.gap(10.);
    if let Review::Ready(plan) = stage {
        let book = plan.metadata();
        body = body
            .child(heading(&book.title, 25., p).wrap_anywhere())
            .child(line(
                book.author
                    .clone()
                    .unwrap_or_else(|| "Unknown author".into()),
            ));
    }
    body = body
        .child(el().h(1.).fill(p.line))
        .child(label("Original file", 14., p.soft))
        .child(line(batch.files[0].display().to_string()));
    match stage {
        Review::Checking => {
            body = body.child(line("Checking book and looking for duplicates…".into()))
        }
        Review::Copying => {
            body = body.child(line("Copying and verifying the library file…".into()))
        }
        Review::Failed(error) => {
            body = body.child(line(error.clone()));
            buttons =
                buttons.child(action("retry", "Try again", p, State::next_file).border(1., p.line));
        }
        Review::Ready(plan) => {
            if let Some(dest) = plan.destination() {
                let bytes = plan.size_bytes();
                body = body
                    .child(label("Library copy", 14., p.soft))
                    .child(line(dest.display().to_string()))
                    .child(el().h(1.).fill(p.line))
                    .child(line(format!(
                        "Copy size: {:.2} MiB ({bytes} bytes)   ·   {:.1} MiB available",
                        bytes as f64 / 1048576.,
                        plan.available_bytes as f64 / 1048576.
                    )))
                    .child(line(
                        "The original stays in place. Hanni also stores catalog and recovery data."
                            .into(),
                    ));
                buttons = buttons.child(primary("confirm", "Add to library", p, State::confirm));
            } else {
                let existing = s
                    .books
                    .iter()
                    .find(|b| Some(b.id.as_str()) == plan.duplicate_id());
                let name = existing.map_or("an existing book", |b| b.title.as_str());
                body = body.child(line(format!("Already in your library as “{name}”. The files are identical. No copy is needed.")));
            }
        }
    }
    if matches!(stage, Review::Ready(_) | Review::Failed(_)) {
        if total > 1 || matches!(stage,Review::Ready(plan) if plan.duplicate_id().is_some()) {
            buttons = buttons.child(action("skip", "Skip", p, State::skip).border(1., p.line));
        }
        let context = match stage {
            Review::Failed(error) => error.clone(),
            Review::Ready(plan) if plan.duplicate_id().is_some() => {
                "Already in your library. Skip this duplicate.".into()
            }
            Review::Ready(plan) => format!(
                "Review {}. Copy size {} bytes.",
                plan.metadata().title,
                plan.size_bytes()
            ),
            _ => String::new(),
        };
        buttons = buttons.child(
            action(
                "cancel-batch",
                if total > 1 {
                    "Cancel remaining"
                } else {
                    "Cancel"
                },
                p,
                State::finish_batch,
            )
            .description(context),
        );
        body = body.child(el().h(6.)).child(buttons);
    }
    col()
        .key("review")
        .w_full()
        .h_full()
        .fill(p.paper)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}
fn recovery(s: &State, p: Theme, width: f32) -> El {
    let w = (width - 32.).clamp(190., 690.);
    let info = |msg: String| {
        text(msg)
            .color(p.soft)
            .font(TextStyle::new(14., 450.).lh(20.))
            .wrap_anywhere()
            .w_full()
    };
    let card = || {
        col()
            .w(w)
            .padding(16.)
            .gap(10.)
            .radius(8.)
            .fill(p.pane)
            .border(1., p.line)
    };
    let header = row()
        .w_full()
        .h(56.)
        .px(12.)
        .gap(14.)
        .center_y()
        .fill(p.pane);
    let header = titlebar(s, header, 12.)
        .child(action("back", "‹ Library", p, State::close_check))
        .child(heading("Library check", 21., p));
    let mut body = col().w(w).gap(14.).py(22.);
    let fine = s.issues.is_empty() && s.damaged.is_empty();
    body = body.child(if s.checking || s.check_failed {
        card().child(
            text(s.status.clone())
                .color(p.ink)
                .font(TextStyle::new(17., 620.))
                .wrap_anywhere()
                .w_full()
                .live_region(rune::LiveRegion::Polite),
        )
    } else if fine {
        organize::all_clear(
            &s.check_result(),
            &format!(
                "Hanni checked the files of {}.",
                organize::books_count(s.books.len())
            ),
            p,
        )
    } else {
        card().child(
            row()
                .gap(12.)
                .center_y()
                .child(rune::icon(&rune_kit::glyphs::WARNING, 26.).color(p.rust))
                .child(heading(&s.check_result(), 20., p)),
        )
    });
    if !s.checking {
        if !s.check_failed && !s.status.is_empty() {
            body = body.child(info(s.status.clone()));
        }
        if !s.damaged.is_empty() {
            body = body.child(info(
                "Hanni cannot find these files, or something changed them. Choose the original or a backup and Hanni will put it back. A changed file is kept as a .bak copy beside the book.".into(),
            ));
            for (id, asset, title) in &s.damaged {
                let key = format!("repair-{}", asset.as_ref().unwrap_or(id));
                let asset = asset.clone();
                let id = id.clone();
                let mut line = row().w(w - 32.).gap(14.).center_y();
                if let Some(b) = s.books.iter().find(|b| b.id == id) {
                    line = line.child(cover(s, b, 48., p));
                }
                body = body.child(
                    card().child(
                        line.child(
                            text(title.clone())
                                .color(p.ink)
                                .font(TextStyle::new(15., 620.))
                                .wrap_anywhere()
                                .grow(1.)
                                .shrink()
                                .min_w(0.),
                        )
                        .child(
                            primary("repair", "Find the file…", p, move |_, tx| {
                                let id = id.clone();
                                let asset = asset.clone();
                                tx.open_file(
                                    FileDialogOptions {
                                        title: "Choose the unchanged book".into(),
                                        add_to_recent: false,
                                        ..Default::default()
                                    },
                                    move |s: &mut State, result, _| match result {
                                        Ok(Some(path)) => {
                                            s.checking = true;
                                            s.send(Job::Repair(id, asset, path))
                                        }
                                        Ok(None) => {}
                                        Err(_) => {
                                            s.status = "Could not open the file chooser.".into()
                                        }
                                    },
                                );
                            })
                            .key(key)
                            .label(format!("Restore {title} from file")),
                        ),
                    ),
                );
            }
        }
        if !s.issues.is_empty() {
            body = body.child(info(
                "These files are in the way. Move them aside, or put back the expected ones from a backup, and check again.".into(),
            ));
            for issue in &s.issues {
                body = body.child(card().child(info(issue.clone())))
            }
        }
        body = body.child(
            row().child(action("check-again", "Check again", p, State::check).border(1., p.line)),
        );
    }
    body = body.child(info(format!("Library folder: {}", s.root.display())));
    col().w_full().h_full().fill(p.paper).child(header).child(
        col()
            .key("library-check")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(row().w_full().justify_center().child(body)),
    )
}
pub fn library(s: &State, cx: &mut Cx<State>) -> El {
    library_view::<{ cfg!(target_os = "macos") }>(s, cx)
}

fn library_view<const FULL_LIST: bool>(s: &State, cx: &mut Cx<State>) -> El {
    if s.reduce_motion {
        cx.reduced_motion(true)
    }
    let (width, height) = cx.window_size();
    let p = palette(s.appearance.dark(cx.system_dark()));
    s.window_buttons.set(cx.chrome_insets().leading);
    if s.addons.open {
        return addons::page(s, p, width);
    }
    if s.reading_busy {
        return below_titlebar(s, p, reading::opening(p, None));
    }
    if let Some(r) = &s.reader {
        let reader = reading::view(s, r, p, width, height);
        if r.awaiting_first_page() {
            return reading::opening(p, Some(reader));
        }
        return reader;
    }
    if s.startup_error {
        let page = col()
            .w_full()
            .h_full()
            .fill(p.paper)
            .padding(26.)
            .gap(16.)
            .child(heading("Cannot open library", 26., p))
            .child(
                text(s.root.display().to_string())
                    .color(p.soft)
                    .wrap_anywhere(),
            )
            .child(text(s.status.clone()).color(p.ink).wrap_anywhere())
            .child(
                text("Choose a writable library folder or an empty folder to start a new library.")
                    .color(p.ink)
                    .wrap_anywhere(),
            )
            .child(
                action("retry-open", "Try again", p, |s, _| {
                    s.startup_error = false;
                    s.send(Job::Retry(s.root.clone()))
                })
                .description(format!("{} Choose a writable library folder.", s.status)),
            )
            .child(primary(
                "choose-library",
                "Choose library folder…",
                p,
                |_, tx| {
                    tx.open_folder(FileDialogOptions::default(), |s: &mut State, result, _| {
                        if let Ok(Some(path)) = result {
                            s.startup_error = false;
                            s.send(Job::Retry(path))
                        }
                    })
                },
            ));
        return below_titlebar(s, p, page);
    }
    #[cfg(any(target_os = "linux", windows))]
    if s.device.open {
        return device::workspace(s, width, p);
    }
    #[cfg(any(target_os = "linux", windows))]
    if let Some(k) = &s.kindle {
        return kindle(k, p, width);
    }
    if s.show_check {
        return recovery(s, p, width);
    }
    if s.desk.open {
        return organize::workspace(s, p, width);
    }
    if s.studio.open {
        return studio::workspace(s, p, width, height);
    }
    if let Some(c) = &s.conversion {
        return below_titlebar(s, p, conversion(c, p, width));
    }
    if let Some(e) = &s.export {
        return below_titlebar(s, p, export(e, p, width));
    }
    if let Some(stage) = &s.batch.review {
        return below_titlebar(s, p, review(s, stage, p, width));
    }
    cx.titlebar_height(TOOLBAR);
    let rail = if width >= 1000. {
        (width * 0.165).clamp(190., 260.)
    } else {
        0.
    };
    let compact = width < 760.;
    s.compact.set(compact);
    let pane = if compact || s.hide_details {
        0.
    } else {
        (width * 0.23).clamp(270., 360.)
    };
    let mut layer = Vec::new();
    let mut content = row().w_full().grow(1.).min_h(0.);
    if rail > 0. {
        content = content.child(filters(s, p, rail))
    }
    if rail == 0. && s.show_filters {
        content = content.child(filters(s, p, width))
    } else if compact && s.inspect {
        content = content.child(details(s, p, width, &mut layer))
    } else {
        content = content.child(center::<FULL_LIST>(
            s,
            p,
            width - rail - pane,
            height,
            &mut layer,
        ));
        if pane > 0. {
            content = content.child(details(s, p, pane, &mut layer))
        }
    }
    if s.book_context.is_open() {
        book_context(s, p, &mut layer);
    }
    collections::overlays(s, p, &mut layer);
    removal::dialog(s, p, &mut layer);
    let status = if s.status.is_empty() {
        crate::keys(&format!(
            "{}     ·     Ctrl F   Search     ·     ↑ ↓   Select a book",
            s.count_label()
        ))
    } else {
        s.status.clone()
    };
    col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(toolbar(s, p, width, rail, &mut layer))
        .child(el().h(1.).fill(p.line))
        .child(content)
        .child(el().h(1.).fill(p.line))
        .child(
            row()
                .h(32.)
                .center_y()
                .px(16.)
                .child(
                    label(status, 13., p.soft)
                        .shrink()
                        .min_w(0.)
                        .live_region(s.library_status_live()),
                )
                .children(undo_button(s, &s.status, p).map(|b| b.h(26.).ml(10.)))
                .child(el().grow(1.))
                .children((s.ready && !s.checking).then(|| {
                    let fine = s.issues.is_empty() && s.damaged.is_empty();
                    let name = if fine {
                        "Library check"
                    } else {
                        "Review issues"
                    };
                    button("health", name, p, State::check)
                        .h(28.)
                        .px(8.)
                        .help("Verify that every file is present and unchanged")
                        .child(label(name, 13., if fine { p.soft } else { p.rust }))
                })),
        )
        .children(layer)
}

#[cfg(test)]
fn sample_books() -> Vec<LibraryBook> {
    use hanni_desktop::catalog::Catalog;
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    for name in ["Alpha", "Beta"] {
        let path = dir.path().join(format!("{name}.txt"));
        std::fs::write(&path, name).unwrap();
        let plan = db.plan_import(&path).unwrap();
        db.commit_import(plan).unwrap();
    }
    db.library_books().unwrap()
}

#[test]
fn headers_clear_the_macos_window_buttons() {
    use rune::{Env, Runtime};
    let left = |s: State, width, key: &str, taken: f32| {
        let mut rt = Runtime::new(s, library, (width, 740.), Env::new(false, 1.));
        let mut insets = rune::ChromeInsets::default();
        insets.leading = taken;
        rt.set_chrome_insets(insets);
        rt.frame(0.);
        rt.frame(0.1);
        rt.presented(key).unwrap().0
    };
    let ready = || State {
        ready: true,
        ..Default::default()
    };
    type Open = fn(&mut State);
    let pages: [(&str, f32, Open); 5] = [
        ("filters", 500., |_| {}),
        ("back", 1200., |s| s.show_check = true),
        ("desk-back", 1200., |s| s.desk.open = true),
        ("studio-back", 1200., |s| s.studio.open = true),
        ("addons-back", 1200., |s| s.addons.open = true),
    ];
    for (key, width, open) in pages {
        let page = || {
            let mut s = ready();
            open(&mut s);
            s
        };
        assert!(left(page(), width, key, 0.)[0] < 20., "{key}");
        assert!(left(page(), width, key, 78.)[0] >= 78., "{key}");
    }
    // The narrow toolbar still fits its last button.
    for width in [420., 480., 500., 512., 590., 600., 700., 1000.] {
        if width >= 480. {
            let search = left(ready(), width, "search", 78.);
            assert!(search[2] >= 112., "{width}: {search:?}");
        }
        let [x, _, w, _] = left(ready(), width, "theme", 78.);
        assert!(x + w <= width, "{width}: {x} + {w}");
    }
    let failed = || State {
        startup_error: true,
        ..Default::default()
    };
    assert!(
        left(failed(), 1200., "retry-open", 78.)[1] > left(failed(), 1200., "retry-open", 0.)[1]
    );
}

#[test]
fn right_click_targets_the_clicked_book_even_without_details() {
    use rune::{Env, Runtime};
    let books = sample_books();
    let id = &books[1].id;
    for (width, grid, action) in [
        (1200., false, "context-favorite"),
        (600., true, "edit"),
        (1200., true, "edit"),
    ] {
        let (jobs, rx) = std::sync::mpsc::channel();
        let mut s = State {
            jobs: Some(jobs),
            ready: true,
            grid,
            hide_details: grid,
            ..Default::default()
        };
        s.replace_books(books.clone());
        s.refresh();
        s.selected = Some(books[0].id.clone());
        let mut rt = Runtime::new(s, library, (width, 740.), Env::new(false, 1.));
        rt.poll = Some(State::poll_details);
        rt.frame(0.);
        rt.frame(0.);
        let [x, y, w, h] = rt.presented(id).unwrap().0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        for _ in 0..10 {
            rt.frame(0.1);
        }
        assert_eq!(rt.state.selected.as_ref(), Some(id));
        assert!(!rt.state.inspect);
        let [x, y, w, h] = rt.presented(action).unwrap().0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..5 {
            rt.frame(0.1);
        }
        assert!(!rt.state.book_context.is_open());
        if action == "edit" {
            assert!(rt.presented("edit-title").is_some());
            assert_eq!(rt.state.desk.fields["title"].text, books[1].title);
            assert!(rt.state.desk.selected.contains(id));
            assert!(rt.state.desk.fields.contains_key("isbn"));
            rt.update(|s, tx| s.desk_back(tx));
            assert!(!rt.state.desk.open);
        } else {
            assert!(
                rx.try_iter()
                    .any(|j| matches!(j, Job::Favorite(ref book,true) if book == id))
            );
        }
    }
}

#[test]
fn double_click_opens_the_clicked_book_in_both_library_views() {
    use rune::{Env, Runtime};
    let books = sample_books();
    let id = &books[1].id;
    for (width, grid, double) in [
        (1200., false, true),
        (1200., true, true),
        (600., false, true),
        (600., true, true),
        (600., false, false),
    ] {
        let (jobs, rx) = std::sync::mpsc::channel();
        let mut s = State {
            jobs: Some(jobs),
            ready: true,
            grid,
            ..Default::default()
        };
        s.replace_books(books.clone());
        s.refresh();
        let mut rt = Runtime::new(s, library, (width, 740.), Env::new(false, 1.));
        rt.poll = Some(State::poll_details);
        rt.frame(0.);
        rt.frame(0.);
        let [x, y, w, h] = rt.presented(id).unwrap().0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert_eq!(rt.state.selected.as_ref(), Some(id));
        assert!(!rt.state.reading_busy && !rt.state.inspect);
        if double {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        for _ in 0..8 {
            rt.frame(0.1);
        }
        let opened = rx
            .try_iter()
            .filter_map(|job| match job {
                Job::Read(crate::reader::Request::Open(book, _, _)) => Some(book),
                _ => None,
            })
            .collect::<Vec<_>>();
        if double {
            assert_eq!(
                opened,
                std::slice::from_ref(id),
                "width={width} grid={grid}"
            );
            assert!(!rt.state.inspect);
        } else {
            assert!(opened.is_empty());
            assert!(rt.state.inspect);
        }
    }
}

#[test]
fn conversion_toolbar_without_a_selection() {
    use rune::{Env, Runtime};
    for width in [320., 510., 800., 1200.] {
        let mut rt = Runtime::new(
            State::default(),
            library,
            (width, 700.),
            Env::new(false, 1.),
        );
        rt.frame(0.);
        let rect = |rt: &Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
                .target
        };
        let click = |rt: &mut Runtime<State>, key: &str| {
            let [x, y, w, h] = rect(rt, key);
            let (x, y) = (x + w / 2., y + h / 2.);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            for _ in 0..4 {
                rt.frame(0.1);
            }
        };
        let theme = rect(&rt, "theme");
        assert!(theme[0] + theme[2] <= width, "{width} {theme:?}");
        click(&mut rt, "queue");
        assert!(rt.state.studio.open && rt.state.studio.queue_only);
        click(&mut rt, "studio-back");
        assert!(!rt.state.studio.open);
        click(&mut rt, "conversion-menu-trigger");
        assert!(rt.state.conversion_menu.is_open());
        click(&mut rt, "folder-cbz");
        assert!(!rt.state.conversion_menu.is_open());
    }
}
