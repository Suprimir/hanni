use hanni_desktop::catalog::{Error, rebuild};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

static NO: AtomicBool = AtomicBool::new(false);

fn files(epub: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(epub)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().into_owned(), data)
        })
        .collect()
}
fn names(epub: &[u8]) -> Vec<String> {
    let mut zip = ZipArchive::new(Cursor::new(epub)).unwrap();
    (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect()
}
fn get(map: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(
        map.get(name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .clone(),
    )
    .unwrap()
}
fn build(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
/// Every XML part must be well formed.
fn well_formed(map: &BTreeMap<String, Vec<u8>>) {
    for (name, data) in map {
        if name.ends_with(".xhtml")
            || name.ends_with(".opf")
            || name.ends_with(".ncx")
            || name.ends_with(".xml")
        {
            let text = std::str::from_utf8(data).unwrap();
            roxmltree::Document::parse_with_options(
                text,
                roxmltree::ParsingOptions {
                    allow_dtd: true,
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
fn nav(map: &BTreeMap<String, Vec<u8>>, path: &str) -> String {
    let text = get(map, path);
    let doc = roxmltree::Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let nav = doc.descendants().find(|n| n.has_tag_name("nav")).unwrap();
    fn list(ol: roxmltree::Node) -> String {
        ol.children()
            .filter(|c| c.has_tag_name("li"))
            .map(|li| {
                let a = li.children().find(|c| c.has_tag_name("a")).unwrap();
                let label = a.text().unwrap_or_default().replace(' ', "_");
                match li.children().find(|c| c.has_tag_name("ol")) {
                    Some(inner) => format!("{label}({})", list(inner)),
                    None => label,
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    list(nav.children().find(|c| c.has_tag_name("ol")).unwrap())
}

const BOOK: &str = "Parte I\n\nCapítulo I: La llegada\n\nEl tren llegó tarde. “Bienvenido”, dijo ella.\n\nCapítulo II\n\nAmaneció sin ruido.\n\nParte II\n\nCAPÍTULO 3 - El regreso\n\nVolvieron en silencio.\n";

fn text(data: &[u8], options: Value) -> Result<Vec<u8>, Error> {
    rebuild::text(data, &options, &NO)
}

#[test]
fn raw_text_becomes_a_valid_epub3_with_a_hierarchical_toc() {
    let out = text(
        BOOK.as_bytes(),
        json!({"title":"Mar & cielo","author":"Ana Ríos","language":"es_MX","identifier":"urn:test:1","modified":"2026-01-02T03:04:05Z"}),
    )
    .unwrap();
    assert_eq!(names(&out)[0], "mimetype");
    let mut zip = ZipArchive::new(Cursor::new(&out[..])).unwrap();
    assert_eq!(
        zip.by_index(0).unwrap().compression(),
        CompressionMethod::Stored
    );
    let map = files(&out);
    well_formed(&map);
    assert_eq!(map["mimetype"], b"application/epub+zip");
    let opf = get(&map, "OEBPS/content.opf");
    for expected in [
        "<dc:title>Mar &amp; cielo</dc:title>",
        "<dc:creator>Ana Ríos</dc:creator>",
        "<dc:language>es-MX</dc:language>",
        "urn:test:1",
        "2026-01-02T03:04:05Z",
        "version=\"3.0\"",
    ] {
        assert!(opf.contains(expected), "{expected}\n{opf}");
    }
    assert_eq!(
        nav(&map, "OEBPS/nav.xhtml"),
        "Parte_I(Capítulo_I:_La_llegada Capítulo_II) Parte_II(CAPÍTULO_3_-_El_regreso)"
    );
    assert!(get(&map, "OEBPS/toc.ncx").contains("playOrder=\"5\""));
    // A part heading shares its file with the first chapter.
    assert!(
        get(&map, "OEBPS/c0001.xhtml")
            .contains("<h1 id=\"h1\">Parte I</h1>\n<h2 id=\"h2\">Capítulo I: La llegada</h2>")
    );
    assert!(get(&map, "OEBPS/c0001.xhtml").contains("“Bienvenido”"));
    // Same inputs, same bytes.
    assert_eq!(out, text(BOOK.as_bytes(), json!({"title":"Mar & cielo","author":"Ana Ríos","language":"es_MX","identifier":"urn:test:1","modified":"2026-01-02T03:04:05Z"})).unwrap());
}

#[test]
fn flat_and_headings_false_give_title_only_contents() {
    for options in [
        json!({"title":"T","flat":true}),
        json!({"title":"T","headings":false}),
    ] {
        let map = files(&text(BOOK.as_bytes(), options).unwrap());
        assert_eq!(nav(&map, "OEBPS/nav.xhtml"), "T");
        let body = get(&map, "OEBPS/c0001.xhtml");
        assert!(!body.contains("<h1") && !body.contains("<h2") && body.contains("<p>Parte I</p>"));
    }
    let map = files(&text(BOOK.as_bytes(), json!({"hierarchy":false})).unwrap());
    assert_eq!(nav(&map, "OEBPS/nav.xhtml").matches('(').count(), 0);
}

#[test]
fn legacy_and_wide_encodings_are_detected_or_forced() {
    let spanish = "El niño comió piñas en la montaña. La canción más bonita habla de la acción y la lección.\n\nCapítulo 2\n\nÉl volvió después.\n";
    let (latin, _, _) = encoding_rs::WINDOWS_1252.encode(spanish);
    let russian = "Привет, мир! Это длинная строка текста для проверки кодировки.\n\nГлава 1\n\nНачало истории.\n";
    let (cyr, _, _) = encoding_rs::WINDOWS_1251.encode(russian);
    let japanese = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。\n\n第一章\n\n始まり。\n";
    let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode(japanese);
    let mut utf16: Vec<u8> = vec![0xff, 0xfe];
    utf16.extend(spanish.encode_utf16().flat_map(u16::to_le_bytes));
    let bare: Vec<u8> = spanish.encode_utf16().flat_map(u16::to_be_bytes).collect();
    for (data, needle, label) in [
        (&latin[..], "niño comió piñas", "windows-1252"),
        (&cyr[..], "Привет, мир", "windows-1251"),
        (&sjis[..], "吾輩は猫である", "Shift_JIS"),
        (&utf16[..], "niño comió piñas", "UTF-16LE"),
        (&bare[..], "niño comió piñas", "UTF-16BE"),
    ] {
        let report = rebuild::text_report(data, &json!({}), &NO).unwrap();
        assert_eq!(report["encoding"], label);
        let map = files(&text(data, json!({})).unwrap());
        assert!(get(&map, "OEBPS/c0001.xhtml").contains(needle), "{label}");
    }
    // Forced labels win, even over a different guess.
    let forced = files(&text(&cyr, json!({"encoding":"cp1251"})).unwrap());
    assert!(get(&forced, "OEBPS/c0001.xhtml").contains("Привет"));
    assert!(matches!(
        text(&latin, json!({"encoding":"utf-8"})),
        Err(Error::Text)
    ));
    assert!(matches!(
        text(&latin, json!({"encoding":"nonsense"})),
        Err(Error::Invalid)
    ));
}

#[test]
fn cleanup_repairs_wrapped_pdf_style_text() {
    let page = |n: u32, body: &str| format!("LA GRAN NOVELA\n\n{body}\n\n{n}\n\u{c}");
    let raw = [
        page(1, "Capítulo 1\n\nEl viajero camino durante horas por el sen-\ndero estrecho, y al caer la tarde encontro\nuna posada vieja junto al rio.\n\nEl posadero lo miro con descon-\nfianza y le ofrecio una cama calida\npara pasar la noche entera."),
        page(2, "Por la manana el viajero se desperto muy\ntemprano y salio sin hacer ruido para\nno molestar a nadie en la casa.\n\nCaminó otra vez hasta el pueblo cer-\ncano donde compro pan y queso."),
        page(3, "Al llegar la noche encendio una hoguera\ny penso en todo lo que habia dejado\natras en su ciudad natal y lejana.\n\nCapítulo 2\n\nNadie lo esperaba en el pueblo."),
        page(4, "Sin embargo una mujer lo saludo desde la\nventana y le pregunto si traia noticias\ndel norte, que hacia meses que faltaban."),
    ]
    .concat();
    let options = json!({"cleanup":true,"language":"es"});
    let report = rebuild::text_report(raw.as_bytes(), &options, &NO).unwrap();
    assert_eq!(report["removed"]["headers"], 4);
    assert_eq!(report["removed"]["numbers"], 4);
    assert_eq!(report["dehyphenated"], 3);
    let map = files(&text(raw.as_bytes(), options).unwrap());
    let body: String = map
        .iter()
        .filter(|(k, _)| k.starts_with("OEBPS/c0"))
        .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
        .collect();
    assert!(!body.contains("GRAN NOVELA"));
    assert!(
        body.contains(
            "sendero estrecho, y al caer la tarde encontro una posada vieja junto al rio."
        )
    );
    assert!(body.contains("desconfianza"));
    assert!(body.contains("cercano"));
    // The paragraph that crosses a removed page break is rejoined.
    assert!(body.contains("lejana."));
    assert_eq!(body.matches("<p>").count(), 7, "{body}");
    // Defaults preserve: nothing is removed or repaired.
    let plain = files(&text(raw.as_bytes(), json!({})).unwrap());
    let all: String = plain
        .iter()
        .filter(|(k, _)| k.ends_with(".xhtml") && k.contains("/c0"))
        .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
        .collect();
    assert!(all.contains("GRAN NOVELA") && all.contains("sen- dero"));
}

#[test]
fn compound_words_and_numbered_lists_survive_cleanup() {
    let raw = "A well-known author wrote that the well-\nknown road was a long and narrow path that\nwound through the hills and the valley below.\n\nShe met Jean-\nPaul at the old mill and they talked until dark.\n";
    let map = files(&text(raw.as_bytes(), json!({"cleanup":true})).unwrap());
    let body = get(&map, "OEBPS/c0001.xhtml");
    assert!(body.contains("the well-known road"), "{body}");
    assert!(body.contains("Jean-Paul"), "{body}");
}

#[test]
fn normalization_quotes_and_find_replace() {
    let raw =
        "Cafe\u{301} \u{fb01}n \"hola\" y 'adios' don't\n\nSegundo   parrafo  con  espacios\n";
    let smart = |o: Value| {
        String::from_utf8(files(&text(raw.as_bytes(), o).unwrap())["OEBPS/c0001.xhtml"].clone())
            .unwrap()
    };
    let body = smart(json!({"cleanup":true,"quotes":"smart"}));
    assert!(body.contains("Café fin “hola” y ‘adios’ don’t"), "{body}");
    assert!(body.contains("Segundo parrafo con espacios"));
    assert!(smart(json!({"language":"de","quotes":"smart"})).contains("„hola“"));
    assert!(
        smart(json!({"quotes":"straight","find":"Segundo","replace":"Tercero"}))
            .contains("Tercero")
    );
    assert!(smart(json!({"find":"   ","replace":" "})).contains("Segundo parrafo  con"));
    assert!(smart(json!({"find":"  con  ","replace":"+"})).contains("parrafo+espacios"));
    // Plain mode keeps the combining sequence.
    assert!(smart(json!({})).contains("Cafe\u{301}"));
    let regex = smart(
        json!({"find":"(\\w+)\\s+(\\w+)$","replace":"$2 $1","regex":true,"ignore_case":true}),
    );
    assert!(
        regex.contains("espacios con") || regex.contains("con espacios"),
        "{regex}"
    );
    let literal = smart(json!({"find":"a.b","replace":"$1"}));
    assert!(!literal.contains("$1"));
    let literal = String::from_utf8(files(&text(b"x a.b y\n\nQ", json!({"find":"a.b","replace":"$1"})).unwrap())["OEBPS/c0001.xhtml"].clone()).unwrap();
    assert!(
        literal.contains("x $1 y"),
        "literal replacement must not expand: {literal}"
    );
    let many = json!({"rules":[{"find":"hola","replace":"adiós"},{"find":"[0-9]+","replace":"#","regex":true}]});
    assert!(smart(many).contains("adiós"));
}

#[test]
fn unsafe_patterns_and_options_are_rejected() {
    for options in [
        json!({"find":""}),
        json!({"find":"x*","regex":true}),
        json!({"find":"(","regex":true}),
        json!({"find":"a{1000}{1000}{1000}","regex":true}),
        json!({"title":5}),
        json!({"language":"not a tag"}),
        json!({"modified":"yesterday"}),
        json!({"quotes":"fancy"}),
        json!({"split_level":9}),
        json!({"chapters":{"op":"add"}}),
        json!({"chapters":[{"op":"explode","at":0}]}),
        json!({"chapters":[{"op":"add"}]}),
        json!({"chapters":[{"op":"add","at":0,"text":"x"}]}),
        json!({"chapters":[{"op":"rename","at":0}]}),
        json!({"rules":[{"replace":"x"}]}),
        json!([]),
    ] {
        assert!(
            matches!(text(BOOK.as_bytes(), options.clone()), Err(Error::Invalid)),
            "{options}"
        );
    }
    // A match-everywhere pattern cannot blow up memory.
    let big = "word ".repeat(1_000_000);
    let options = json!({"find":"\\b","regex":true,"replace":"x".repeat(1024)});
    assert!(matches!(text(big.as_bytes(), options), Err(Error::Text)));
}

#[test]
fn heading_detection_is_multilingual_and_conservative() {
    let raw = "Prologue\n\nIt began.\n\nChapter Three: The Storm\n\nRain.\n\nCHAPITRE IV\n\nPluie.\n\nKapitel 5\n\nRegen.\n\nCapitolo VI - Il mare\n\nAcqua.\n\nLivro Segundo\n\nTexto.\n\nSección 7\n\nMás.\n\n第一章 始まり\n\n本文。\n\n## Markdown title\n\nBody.\n\n1.2 Numbered section\n\nBody.\n\nChapter 3 shows that the model fits the data well enough to continue.\n\nThe chapter ends here.\n";
    let report = rebuild::text_report(raw.as_bytes(), &json!({}), &NO).unwrap();
    let titles: Vec<&str> = report["chapters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Prologue",
            "Chapter Three: The Storm",
            "CHAPITRE IV",
            "Kapitel 5",
            "Capitolo VI - Il mare",
            "Livro Segundo",
            "Sección 7",
            "第一章 始まり",
            "Markdown title",
            "1.2 Numbered section"
        ]
    );
    let levels: Vec<u64> = report["chapters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["level"].as_u64().unwrap())
        .collect();
    assert_eq!(levels, [2, 2, 2, 2, 2, 1, 3, 2, 2, 2]);
    // Bare numerals only count as a rising sequence.
    let seq = "I\n\nOne.\n\nII\n\nTwo.\n\nIII\n\nThree.\n";
    assert_eq!(
        rebuild::text_report(seq.as_bytes(), &json!({}), &NO).unwrap()["chapters"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let alone = "I\n\nI went home.\n";
    assert!(
        rebuild::text_report(alone.as_bytes(), &json!({}), &NO).unwrap()["chapters"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let caps = "THE BEGINNING\n\nSome text here.\n";
    assert!(
        rebuild::text_report(caps.as_bytes(), &json!({}), &NO).unwrap()["chapters"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(rebuild::text_report(caps.as_bytes(), &json!({"caps_headings":true}), &NO).unwrap()["chapters"].as_array().unwrap().len(), 1);
}

#[test]
fn manual_chapter_edits_split_join_and_delete() {
    let raw = "Intro text.\n\nChapter 1\n\nOne.\n\nChapter 2\n\nTwo.\n\nInterlude bit\n\nThree.\n\nJUNK LINE\n\nEnd.\n";
    let report = rebuild::text_report(raw.as_bytes(), &json!({}), &NO).unwrap();
    assert_eq!(report["files"], 3);
    let options = json!({"chapters":[
        {"op":"rename","at":3,"title":"Second"},
        {"op":"add","text":"Interlude bit","level":3,"title":"Bit"},
        {"op":"level","text":"Chapter 1","level":1},
        {"op":"join","text":"Chapter 2"},
        {"op":"split","at":6},
        {"op":"delete","text":"JUNK LINE"},
        {"op":"remove","at":99}
    ]});
    assert!(matches!(
        text(raw.as_bytes(), options.clone()),
        Err(Error::Invalid)
    ));
    let mut edits = options["chapters"].as_array().unwrap().clone();
    edits.pop();
    let options = json!({"chapters":edits});
    let report = rebuild::text_report(raw.as_bytes(), &options, &NO).unwrap();
    let chapters = report["chapters"].as_array().unwrap();
    assert_eq!(
        chapters
            .iter()
            .map(|c| c["title"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Chapter 1", "Second", "Bit"]
    );
    assert_eq!(
        chapters
            .iter()
            .map(|c| c["level"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    // Chapter 2 is joined to chapter 1, a split starts a file at "Three.".
    assert_eq!(report["files"], 3);
    let map = files(&text(raw.as_bytes(), options).unwrap());
    assert!(!(0..4).any(|n| {
        map.get(&format!("OEBPS/c{:04}.xhtml", n + 1))
            .is_some_and(|f| String::from_utf8_lossy(f).contains("JUNK"))
    }));
    assert_eq!(nav(&map, "OEBPS/nav.xhtml"), "Chapter_1(Second(Bit))");
    assert!(
        get(&map, "OEBPS/c0003.xhtml").contains("<p>Three.</p>")
            && !get(&map, "OEBPS/c0002.xhtml").contains("Three.")
    );
}

#[test]
fn files_are_split_by_size_and_headings_are_bounded() {
    let para = "Lorem ipsum dolor sit amet. ".repeat(40);
    let raw = vec![para; 120].join("\n\n");
    let report =
        rebuild::text_report(raw.as_bytes(), &json!({"max_file_bytes":16384}), &NO).unwrap();
    assert!(report["files"].as_u64().unwrap() >= 7);
    let flat = text(raw.as_bytes(), json!({"max_file_bytes":16384})).unwrap();
    assert_eq!(nav(&files(&flat), "OEBPS/nav.xhtml"), "Untitled");
    let many: String = (1..=10_001)
        .map(|n| format!("Chapter {n}\n\nx\n\n"))
        .collect();
    assert!(matches!(
        text(many.as_bytes(), json!({})),
        Err(Error::TooManyHeadings)
    ));
    assert!(text(many.as_bytes(), json!({"flat":true})).is_ok());
}

#[test]
fn text_limits_and_cancellation() {
    assert!(matches!(text(b"", json!({})), Err(Error::Text)));
    assert!(matches!(text(b" \n\t\n", json!({})), Err(Error::Text)));
    assert!(matches!(
        text(&vec![b'a'; (8 << 20) + 1], json!({})),
        Err(Error::Text)
    ));
    assert!(text(&vec![b'a'; 1 << 20], json!({})).is_ok());
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        rebuild::text(b"hola", &json!({}), &cancelled),
        Err(Error::Cancelled)
    ));
    cancelled.store(false, Ordering::Relaxed);
    // Control characters XML cannot carry are dropped, not emitted.
    let map = files(&text(b"a\x00b\x07c \xef\xbb\xbfd\n", json!({})).unwrap());
    well_formed(&map);
    assert!(get(&map, "OEBPS/c0001.xhtml").contains("<p>abc d</p>"));
}

fn fixture() -> Vec<(&'static str, Vec<u8>)> {
    let page = |n: u32, body: &str| format!("<p class=\"run\">LA GRAN NOVELA</p>{body}<p>{n}</p>");
    let ch1 = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Uno</title><link rel=\"stylesheet\" href=\"../css/book.css\"/></head><body>\n<h1 id=\"c1\">Parte primera</h1>\n<h2>Capítulo I</h2>\n{}{}<p>Ver <a href=\"#n1\" epub:type=\"noteref\">1</a>, <a href=\"ch2.xhtml#end\">el final</a> y <a href=\"https://example.com/x\">fuera</a>.</p><img src=\"../img/pic.png\" alt=\"pic\"/><aside epub:type=\"footnote\" id=\"n1\"><p>12</p></aside><pre>  keep \"this\"\nex-\nact</pre></body></html>",
        page(
            1,
            "<p>El viajero camino por el sen-\ndero y dijo: \"hola\" al amigo que lo esperaba.</p>"
        ),
        page(
            2,
            "<p>Segundo parrafo largo con <em>texto</em> enfatico y algo mas para rellenar la pagina.</p>"
        ),
    );
    let ch2 = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Dos</title></head><body><h2 id=\"end\">Capítulo II</h2>{}{}<p>Fin.</p><p class=\"pg\" id=\"p77\">77</p><p>Referenciado <a href=\"#p77\">p. 77</a></p></body></html>",
        page(
            3,
            "<p>Mas texto del libro aqui, con bastante contenido para contar.</p>"
        ),
        page(4, "<p>Y otro parrafo final en esta pagina del libro.</p>"),
    );
    vec![
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_vec()),
        ("OPS/book.opf", br#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:1</dc:identifier><dc:title>Viejo</dc:title><dc:language>es</dc:language><meta property="dcterms:modified">2020-01-01T00:00:00Z</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/><item id="a" href="text/ch1.xhtml" media-type="application/xhtml+xml"/><item id="b" href="text/ch2.xhtml" media-type="application/xhtml+xml"/><item id="css" href="css/book.css" media-type="text/css"/><item id="img" href="img/pic.png" media-type="image/png"/></manifest><spine toc="ncx"><itemref idref="a"/><itemref idref="b"/></spine></package>"#.to_vec()),
        ("OPS/nav.xhtml", br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Nav</title></head><body><nav epub:type="toc"><h1>Contenido</h1><ol><li><a href="text/ch1.xhtml">Viejo</a></li></ol></nav><nav epub:type="landmarks"><ol><li><a epub:type="bodymatter" href="text/ch1.xhtml">Inicio</a></li></ol></nav></body></html>"#.to_vec()),
        ("OPS/toc.ncx", br#"<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><head><meta name="dtb:uid" content="urn:uuid:1"/><meta name="dtb:depth" content="1"/></head><docTitle><text>Viejo</text></docTitle><navMap><navPoint id="n" playOrder="1"><navLabel><text>Viejo</text></navLabel><content src="text/ch1.xhtml"/></navPoint></navMap></ncx>"#.to_vec()),
        ("OPS/text/ch1.xhtml", ch1.into_bytes()),
        ("OPS/text/ch2.xhtml", ch2.into_bytes()),
        ("OPS/css/book.css", b"p{margin:0}".to_vec()),
        ("OPS/img/pic.png", vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
    ]
}
fn epub() -> Vec<u8> {
    let list = fixture();
    build(&list.iter().map(|(n, d)| (*n, &d[..])).collect::<Vec<_>>())
}
fn apply(data: &[u8], options: Value) -> Result<Vec<u8>, Error> {
    rebuild::apply(data, &options, &NO)
}

#[test]
fn apply_without_options_changes_nothing() {
    let source = epub();
    for options in [json!({}), Value::Null, json!({"cleanup":false})] {
        let out = apply(&source, options).unwrap();
        assert_eq!(files(&out), files(&source));
    }
}

#[test]
fn apply_edits_metadata_only_in_the_package() {
    let source = epub();
    let out = apply(&source, json!({"title":"Nuevo & mejor","author":"Ana","language":"pt-BR","modified":"2030-01-01T00:00:00Z"})).unwrap();
    let (before, after) = (files(&source), files(&out));
    let opf = get(&after, "OPS/book.opf");
    assert!(
        opf.contains("<dc:title>Nuevo &amp; mejor</dc:title>")
            && opf.contains("<dc:language>pt-BR</dc:language>")
    );
    assert!(
        opf.contains("<dc:creator xmlns:dc=\"http://purl.org/dc/elements/1.1/\">Ana</dc:creator>")
    );
    assert!(opf.contains("2030-01-01T00:00:00Z") && !opf.contains("2020-01-01"));
    for (name, data) in &before {
        if name != "OPS/book.opf" {
            assert_eq!(after.get(name), Some(data), "{name}");
        }
    }
    well_formed(&after);
    assert_eq!(names(&out), names(&source));
}

#[test]
fn apply_cleanup_removes_running_text_but_keeps_notes_links_and_verbatim() {
    let source = epub();
    let out = apply(
        &source,
        json!({"cleanup":true,"quotes":"smart","language":"es"}),
    )
    .unwrap();
    let map = files(&out);
    well_formed(&map);
    let one = get(&map, "OPS/text/ch1.xhtml");
    let two = get(&map, "OPS/text/ch2.xhtml");
    assert!(!one.contains("GRAN NOVELA") && !two.contains("GRAN NOVELA"));
    assert!(
        !one.contains("<p>1</p>")
            && !one.contains("<p>2</p>")
            && !two.contains("<p>3</p>")
            && !two.contains("<p>4</p>")
    );
    assert!(one.contains("sendero y dijo: “hola” al"), "{one}");
    // The footnote "12", the referenced "77" and the preformatted block stay.
    assert!(one.contains("<aside epub:type=\"footnote\" id=\"n1\"><p>12</p></aside>"));
    assert!(two.contains("<p class=\"pg\" id=\"p77\">77</p>"));
    assert!(one.contains("<pre>  keep \"this\"\nex-\nact</pre>"));
    // Links, images and styles are intact, byte for byte where untouched.
    for needle in [
        "<a href=\"#n1\" epub:type=\"noteref\">1</a>",
        "<a href=\"ch2.xhtml#end\">el final</a>",
        "<a href=\"https://example.com/x\">fuera</a>",
        "<img src=\"../img/pic.png\" alt=\"pic\"/>",
        "<link rel=\"stylesheet\" href=\"../css/book.css\"/>",
        "<em>texto</em>",
    ] {
        assert!(one.contains(needle) || two.contains(needle), "{needle}");
    }
    let before = files(&source);
    for name in [
        "OPS/css/book.css",
        "OPS/img/pic.png",
        "OPS/nav.xhtml",
        "OPS/toc.ncx",
    ] {
        assert_eq!(map[name], before[name]);
    }
    assert!(!get(&map, "OPS/book.opf").contains("2020-01-01T00:00:00Z"));
    // Cleanup alone never touches the contents.
    let report = rebuild::apply_report(&source, &json!({"cleanup":true}), &NO).unwrap();
    assert_eq!(report["toc"], "kept");
    assert_eq!(report["removed"]["headers"], 4);
    assert_eq!(report["removed"]["numbers"], 4);
}

#[test]
fn apply_find_replace_runs_inside_text_nodes_only() {
    let out = apply(&epub(), json!({"find":"viajero","replace":"caminante"})).unwrap();
    let one = get(&files(&out), "OPS/text/ch1.xhtml");
    assert!(one.contains("El caminante camino") && one.contains("<em>texto</em>"));
    assert!(one.contains("class=\"run\""), "markup is untouched");
    let none = apply(&epub(), json!({"find":"class","replace":"x"})).unwrap();
    assert_eq!(files(&none), files(&epub()));
}

#[test]
fn apply_rebuilds_a_hierarchical_toc_in_nav_and_ncx() {
    let source = epub();
    let out = apply(&source, json!({"headings":true,"title":"Libro"})).unwrap();
    let map = files(&out);
    well_formed(&map);
    assert_eq!(
        nav(&map, "OPS/nav.xhtml"),
        "Parte_primera(Capítulo_I Capítulo_II)"
    );
    let nav_xml = get(&map, "OPS/nav.xhtml");
    assert!(nav_xml.contains("<h1>Contenido</h1>") && nav_xml.contains("epub:type=\"landmarks\""));
    assert!(
        nav_xml.contains("href=\"text/ch1.xhtml#c1\"")
            && nav_xml.contains("href=\"text/ch2.xhtml#end\"")
    );
    let ncx = get(&map, "OPS/toc.ncx");
    assert!(
        ncx.contains("<meta name=\"dtb:depth\" content=\"2\"/>")
            && ncx.contains("content src=\"text/ch1.xhtml#c1\"")
    );
    assert!(ncx.contains("playOrder=\"3\""));
    // The unnumbered heading got a fresh id; existing ids were kept.
    let one = get(&map, "OPS/text/ch1.xhtml");
    assert!(one.contains("<h2 id=\"hanni-1\">Capítulo I</h2>") && one.contains("<h1 id=\"c1\">"));
    // Flat means title-only.
    let flat = files(&apply(&source, json!({"flat":true,"title":"Libro"})).unwrap());
    assert_eq!(nav(&flat, "OPS/nav.xhtml"), "Libro");
    assert_eq!(
        nav(
            &files(&apply(&source, json!({"headings":true,"hierarchy":false})).unwrap()),
            "OPS/nav.xhtml"
        )
        .matches('(')
        .count(),
        0
    );
}

#[test]
fn apply_manual_chapter_edits_and_text_detection() {
    let source = epub();
    let report = rebuild::apply_report(&source, &json!({"headings":true}), &NO).unwrap();
    let titles: Vec<&str> = report["chapters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Parte primera", "Capítulo I", "Capítulo II"]);
    let out = apply(
        &source,
        json!({"chapters":[
            {"op":"rename","at":0,"title":"Primera parte"},
            {"op":"remove","text":"Capítulo II"},
            {"op":"add","text":"Fin.","title":"El fin","level":2},
            {"op":"level","at":1,"level":2}
        ]}),
    )
    .unwrap();
    let map = files(&out);
    well_formed(&map);
    assert_eq!(
        nav(&map, "OPS/nav.xhtml"),
        "Primera_parte(Capítulo_I El_fin)"
    );
    assert!(get(&map, "OPS/text/ch2.xhtml").contains("<p id=\"hanni-1\">Fin.</p>"));
    assert!(matches!(
        apply(&source, json!({"chapters":[{"op":"split","at":0}]})),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        apply(&source, json!({"chapters":[{"op":"remove","at":50}]})),
        Err(Error::Invalid)
    ));

    // Heading-like paragraphs are listed too.
    let mut list = fixture();
    list[5].1 = br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Chapter One</p><p>text</p><p>Chapter Two: Rain</p><p>more</p></body></html>"#.to_vec();
    let book = build(&list.iter().map(|(n, d)| (*n, &d[..])).collect::<Vec<_>>());
    let report = rebuild::apply_report(&book, &json!({"headings":true}), &NO).unwrap();
    assert_eq!(
        report["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["source"] == "text")
            .count(),
        2
    );
    let kept = rebuild::apply_report(&book, &json!({"headings":true,"detect":false}), &NO).unwrap();
    assert_eq!(
        kept["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["source"] == "text")
            .count(),
        0
    );
}

#[test]
fn apply_skips_documents_it_cannot_edit_safely() {
    let mut list = fixture();
    list[5].1 = b"<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>&nbsp;broken &undefined;</p></body></html>".to_vec();
    let book = build(&list.iter().map(|(n, d)| (*n, &d[..])).collect::<Vec<_>>());
    let report =
        rebuild::apply_report(&book, &json!({"cleanup":true,"quotes":"smart"}), &NO).unwrap();
    assert_eq!(report["skipped"].as_array().unwrap().len(), 1);
    let out = apply(&book, json!({"cleanup":true,"quotes":"smart"})).unwrap();
    assert_eq!(
        files(&out)["OPS/text/ch1.xhtml"],
        files(&book)["OPS/text/ch1.xhtml"]
    );
}

#[test]
fn apply_rejects_unsafe_or_unsupported_archives() {
    let list = fixture();
    let with = |extra: &[(&str, &[u8])]| {
        let mut all: Vec<(&str, &[u8])> = list.iter().map(|(n, d)| (*n, &d[..])).collect();
        all.extend_from_slice(extra);
        build(&all)
    };
    let drm = with(&[("META-INF/encryption.xml", br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></enc:EncryptedData></encryption>"#)]);
    assert!(matches!(
        apply(&drm, json!({"cleanup":true})),
        Err(Error::Reader)
    ));
    let fonts = with(&[("META-INF/encryption.xml", br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/></enc:EncryptedData></encryption>"#)]);
    assert!(apply(&fonts, json!({"cleanup":true})).is_ok());
    assert!(matches!(
        apply(&with(&[("../evil.txt", b"x")]), json!({})),
        Err(Error::Reader)
    ));
    assert!(matches!(
        apply(&with(&[("/abs.txt", b"x")]), json!({})),
        Err(Error::Reader)
    ));
    assert!(matches!(apply(b"not a zip", json!({})), Err(Error::Reader)));
    let wrong = build(&[("mimetype", b"text/plain"), ("a.txt", b"x")]);
    assert!(matches!(apply(&wrong, json!({})), Err(Error::Reader)));
    let no_container = build(&[("mimetype", b"application/epub+zip")]);
    assert!(matches!(
        apply(&no_container, json!({})),
        Err(Error::Reader)
    ));
    let mut many: Vec<(String, Vec<u8>)> =
        vec![("mimetype".into(), b"application/epub+zip".to_vec())];
    many.extend((0..10_001).map(|n| (format!("f{n}.txt"), Vec::new())));
    let refs: Vec<(&str, &[u8])> = many.iter().map(|(n, d)| (n.as_str(), &d[..])).collect();
    assert!(matches!(
        apply(&build(&refs), json!({})),
        Err(Error::KindleLimit)
    ));
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        rebuild::apply(&epub(), &json!({"cleanup":true}), &cancelled),
        Err(Error::Cancelled)
    ));
}

#[test]
fn apply_output_opens_again_and_round_trips() {
    let first = apply(&epub(), json!({"cleanup":true,"headings":true})).unwrap();
    let second = apply(&first, json!({"cleanup":true,"headings":true})).unwrap();
    assert_eq!(
        files(&first)["OPS/text/ch1.xhtml"],
        files(&second)["OPS/text/ch1.xhtml"]
    );
    assert_eq!(
        nav(&files(&first), "OPS/nav.xhtml"),
        nav(&files(&second), "OPS/nav.xhtml")
    );
    // Text output can be fed back through apply.
    let made = text(BOOK.as_bytes(), json!({"title":"T"})).unwrap();
    let again = apply(&made, json!({"headings":true,"quotes":"straight"})).unwrap();
    let map = files(&again);
    well_formed(&map);
    assert!(get(&map, "OEBPS/c0001.xhtml").contains("\"Bienvenido\""));
    assert_eq!(
        nav(&map, "OEBPS/nav.xhtml"),
        "Parte_I(Capítulo_I:_La_llegada Capítulo_II) Parte_II(CAPÍTULO_3_-_El_regreso)"
    );
}
