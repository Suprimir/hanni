//! Continuous reading of a book: the end of a chapter and the start of the next share the
//! screen. Every chapter stays a document of its own in the renderer, with its styles and text
//! offsets. This decides which ones show and joins their pictures and reports.
use hanni_desktop::catalog::publisher::Destination;
use serde_json::{Value, json};
use std::collections::HashMap;

type Frame = Result<(Value, Vec<u8>), Box<dyn std::error::Error>>;

/// A document and the contents entries inside it.
struct Doc {
    path: String,
    first: usize,
    targets: Vec<(usize, String)>,
}
/// A chapter on screen: from `top` to `until`, `shift` below its place in its own view.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    doc: usize,
    top: i64,
    until: i64,
    shift: i64,
}
struct Place {
    doc: usize,
    /// How far the top of the screen is into that document.
    pos: i64,
    parts: Vec<Part>,
    /// Rows left empty under the last chapter.
    blank: i64,
    /// Whether nothing comes after what is on screen.
    end: bool,
}
pub struct Flow {
    docs: Vec<Doc>,
    /// Heights for the size and style in `key`. Zero is a document that cannot be shown.
    heights: HashMap<usize, i64>,
    key: Value,
    /// What is on screen, and the chapter that the reader was told.
    place: Option<(Place, usize)>,
}
/// Keeps the words of each document apart from those of the others.
const APART: i64 = 1 << 34;

impl Flow {
    pub fn new(sections: &[Destination]) -> Self {
        let mut docs: Vec<Doc> = vec![];
        for (i, (path, fragment, _)) in sections.iter().enumerate() {
            if docs.last().is_none_or(|d| d.path != *path) {
                docs.push(Doc {
                    path: path.clone(),
                    first: i,
                    targets: vec![],
                });
            }
            if !fragment.is_empty() {
                let doc = docs.last_mut().unwrap();
                doc.targets.push((i, fragment.clone()));
            }
        }
        Self {
            docs,
            heights: HashMap::new(),
            key: Value::Null,
            place: None,
        }
    }
    fn doc(&self, section: usize) -> usize {
        self.docs.partition_point(|d| d.first <= section).max(1) - 1
    }
    /// Answer a request of the reader. `ask` sends one to the renderer.
    pub fn frame(&mut self, msg: &Value, ask: &mut dyn FnMut(&Value) -> Frame) -> Frame {
        let section = msg["section"].as_u64().unwrap_or(0) as usize;
        if msg["op"] == "preview" {
            return self.preview(msg, ask);
        }
        if msg["style"][1] != 0 {
            self.place = None;
            let (mut info, rgba) = ask(msg)?;
            apart(&mut info, self.doc(section), 0);
            return Ok((info, rgba));
        }
        let key = json!([msg["w"], msg["h"], msg["style"]]);
        let stale = self.key != key;
        if stale {
            self.key = key;
            self.heights.clear();
        }
        let op = msg["op"].as_str().unwrap_or_default();
        let height = msg["h"].as_i64().unwrap_or(1);
        let delta = msg["delta"].as_i64().unwrap_or(0);
        let doc = self.doc(section);
        let stays = matches!(op, "scroll" | "turn" | "refresh" | "select");
        let was_blank = self.place.as_ref().is_some_and(|(p, _)| p.blank > 0);
        let (from, start) = match &self.place {
            Some((place, told)) if stays && !stale && *told == doc => (place.doc, place.pos),
            _ => (
                doc,
                self.measure(msg, doc, if stays { "layout" } else { op }, ask)?,
            ),
        };
        let moved = match op {
            "scroll" => delta,
            "turn" => delta * (height - 42).max(1),
            _ => 0,
        };
        // Going to a chapter puts it at the top, even if the book ends before the screen does.
        // Moving on stops at the end.
        let pull = |blank: i64| match op {
            "scroll" | "turn" => blank.min(moved.max(0)),
            "start" | "link" => 0,
            "last" | "jump" => blank,
            _ if was_blank => 0,
            _ => blank,
        };
        let mut tries = 0;
        let (mut place, mut shown) = 'place: loop {
            let mut place = self.place_at(msg, from, start + moved, height, ask)?;
            let back = pull(place.blank);
            if back > 0 {
                place = self.place_at(msg, place.doc, place.pos - back, height, ask)?;
            }
            if place.parts.is_empty() {
                return Err("No chapter can be shown".into());
            }
            let mut shown = vec![];
            for i in 0..place.parts.len() {
                let (info, rgba) = ask(&self.show(msg, &place, i, height))?;
                let part = &mut place.parts[i];
                let size = info["size"].as_i64().unwrap_or(1).max(1);
                // Late fonts or pictures can change a height that was already used.
                if self.heights.insert(part.doc, size) != Some(size) && tries < 3 {
                    tries += 1;
                    continue 'place;
                }
                part.shift = info["scroll"].as_f64().unwrap_or(0.).round() as i64 + part.top;
                shown.push((info, rgba));
            }
            break (place, shown);
        };
        let rgba = join(
            &place.parts,
            &mut shown,
            msg["w"].as_i64().unwrap_or(1),
            height,
        );
        let infos: Vec<_> = shown.into_iter().map(|s| s.0).collect();
        let info = self.report(msg, &mut place, infos);
        let told = self.doc(info["section"].as_u64().unwrap_or(0) as usize);
        self.place = Some((place, told));
        Ok((info, rgba))
    }
    /// Where an operation leads inside a document, which also tells how tall it is.
    fn measure(
        &mut self,
        msg: &Value,
        doc: usize,
        op: &str,
        ask: &mut dyn FnMut(&Value) -> Frame,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        let mut msg = msg.clone();
        msg["op"] = "preview".into();
        msg["measure"] = op.into();
        msg["flow"] = true.into();
        msg["shown"] = 4.into();
        msg["pick"] = Value::Null;
        msg["path"] = self.docs[doc].path.as_str().into();
        let (info, _) = ask(&msg)?;
        let size = if info["broken"] == true {
            0
        } else {
            info["size"].as_i64().unwrap_or(1).max(1)
        };
        self.heights.insert(doc, size);
        Ok(info["pos"].as_i64().unwrap_or(0))
    }
    fn height(
        &mut self,
        msg: &Value,
        doc: usize,
        ask: &mut dyn FnMut(&Value) -> Frame,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        if let Some(size) = self.heights.get(&doc) {
            return Ok(*size);
        }
        self.measure(msg, doc, "last", ask)?;
        Ok(self.heights[&doc])
    }
    /// The chapters on a screen that starts `pos` into `doc`, which may be past either end.
    fn place_at(
        &mut self,
        msg: &Value,
        mut doc: usize,
        mut pos: i64,
        height: i64,
        ask: &mut dyn FnMut(&Value) -> Frame,
    ) -> Result<Place, Box<dyn std::error::Error>> {
        while pos < 0 {
            if doc == 0 {
                pos = 0;
                break;
            }
            doc -= 1;
            pos += self.height(msg, doc, ask)?;
        }
        while doc + 1 < self.docs.len() {
            let size = self.height(msg, doc, ask)?;
            if pos < size {
                break;
            }
            pos -= size;
            doc += 1;
        }
        let (mut top, mut next, mut parts) = (-pos, doc, vec![]);
        while top < height && next < self.docs.len() {
            let size = self.height(msg, next, ask)?;
            if size > 0 && top + size > 0 {
                parts.push(Part {
                    doc: next,
                    top,
                    until: (top + size).min(height),
                    shift: 0,
                });
            }
            top += size;
            next += 1;
        }
        let end = next == self.docs.len() && top <= height;
        if let Some(last) = parts.last_mut()
            && end
        {
            last.until = height;
        }
        Ok(Place {
            doc,
            pos,
            parts,
            blank: if end { height - top } else { 0 },
            end,
        })
    }
    fn show(&self, msg: &Value, place: &Place, i: usize, height: i64) -> Value {
        let part = &place.parts[i];
        let doc = &self.docs[part.doc];
        let mut out = msg.clone();
        out["op"] = "show".into();
        out["flow"] = true.into();
        out["shown"] = place.parts.len().into();
        out["path"] = doc.path.as_str().into();
        out["fragment"] = "".into();
        out["section"] = doc.first.into();
        out["targets"] = json!(doc.targets);
        out["pos"] = (-part.top).into();
        out["until"] = part.until.into();
        out["marks"] = msg["marks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| self.doc(m[3].as_u64().unwrap_or(0) as usize) == part.doc)
            .cloned()
            .collect();
        out["pick"] = Value::Null;
        if let Some((at, pick, view)) = self.pick(msg)
            && at.doc == part.doc
        {
            out["pick"] = pick;
            out["view"] = view;
        }
        if i + 1 == place.parts.len() {
            // Have the neighbors open before they are needed.
            let last = part.top + self.heights.get(&part.doc).copied().unwrap_or(0);
            let before = place.doc.checked_sub(1).filter(|_| place.pos < 2 * height);
            let after = Some(part.doc + 1).filter(|n| *n < self.docs.len() && last < 3 * height);
            out["near"] = [before, after]
                .into_iter()
                .flatten()
                .map(|n| self.docs[n].path.as_str())
                .collect();
        }
        out
    }
    /// The chapter where a selection starts, and the selection inside its view.
    fn pick(&self, msg: &Value) -> Option<(&Part, Value, Value)> {
        let at: Vec<f64> = msg["pick"]
            .as_array()?
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        let [x, y, u, v] = at[..] else { return None };
        let parts = &self.place.as_ref()?.0.parts;
        let part = parts.iter().find(|p| y < p.until as f64).or(parts.last())?;
        let (lo, hi) = (part.top.max(0) as f64, part.until as f64 - 1.);
        let inside = |y: f64| y.clamp(lo, hi.max(lo)) - part.shift as f64;
        Some((
            part,
            json!([x, inside(y), u, inside(v)]),
            json!([part.top.max(0) - part.shift, part.until - part.shift]),
        ))
    }
    fn preview(&mut self, msg: &Value, ask: &mut dyn FnMut(&Value) -> Frame) -> Frame {
        let Some((part, pick, view)) = self.pick(msg) else {
            return ask(msg);
        };
        let shift = part.shift;
        let mut out = msg.clone();
        out["path"] = self.docs[part.doc].path.as_str().into();
        out["pick"] = pick;
        out["view"] = view;
        out["flow"] = true.into();
        out["shown"] = self.place.as_ref().map_or(1, |p| p.0.parts.len()).into();
        let (mut info, rgba) = ask(&out)?;
        lower(&mut info["boxes"], &[1], shift);
        Ok((info, rgba))
    }
    /// One report for the whole screen, about the first chapter that has something on it.
    fn report(&self, msg: &Value, place: &mut Place, mut infos: Vec<Value>) -> Value {
        let asked = msg["section"].as_u64().unwrap_or(0) as usize;
        let kept = matches!(msg["op"].as_str(), Some("layout" | "refresh" | "select"))
            && msg["anchor"].as_i64().unwrap_or(-1) >= 0;
        let same = |p: &Part| p.doc == self.doc(asked);
        let main = kept
            .then(|| place.parts.iter().position(same))
            .flatten()
            .or_else(|| infos.iter().position(|i| i["anchor"].as_i64() >= Some(0)))
            .unwrap_or(0);
        for (info, part) in infos.iter_mut().zip(&place.parts) {
            apart(info, part.doc, part.shift);
            lower(&mut info["boxes"], &[1], part.shift);
            for link in info["links"].as_array_mut().into_iter().flatten() {
                lower(&mut link["boxes"], &[1], part.shift);
            }
            let section = info["section"].clone();
            for mark in info["visible"].as_array_mut().into_iter().flatten() {
                lower(&mut mark[2], &[1], part.shift);
                if let Some(mark) = mark.as_array_mut() {
                    mark.push(section.clone());
                }
            }
        }
        let mut out = infos[main].clone();
        for name in ["words", "links", "visible", "copies", "moved"] {
            out[name] = infos
                .iter_mut()
                .flat_map(|i| {
                    i[name]
                        .as_array_mut()
                        .map(std::mem::take)
                        .unwrap_or_default()
                })
                .collect();
        }
        out["text"] = infos
            .iter()
            .filter_map(|i| i["text"].as_str().map(str::trim))
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
            .into();
        if let Some(picked) = infos.iter().find(|i| i["selection"].is_array()) {
            for name in ["selection", "boxes"] {
                out[name] = picked[name].clone();
            }
            out["pickPage"] = picked["section"].clone();
        }
        if kept && same(&place.parts[main]) {
            out["anchor"] = msg["anchor"].clone();
            out["shift"] = msg["shift"].clone();
        } else if out["anchor"].as_i64() < Some(0) {
            out["anchor"] = 0.into();
        }
        // Several contents entries can lead to one spot: keep the one that was chosen.
        if same(&place.parts[main])
            && !matches!(
                msg["op"].as_str(),
                Some("scroll" | "turn" | "link" | "jump")
            )
        {
            out["section"] = asked.into();
        }
        out["top"] = (place.doc == 0 && place.pos == 0).into();
        out["bottom"] = place.end.into();
        out
    }
}
/// Move the vertical coordinates `at` of a list of boxes.
fn lower(list: &mut Value, at: &[usize], by: i64) {
    for item in list.as_array_mut().into_iter().flatten() {
        for i in at {
            if let Some(y) = item[*i].as_f64() {
                item[*i] = (y + by as f64).into();
            }
        }
    }
}
fn apart(info: &mut Value, doc: usize, shift: i64) {
    for word in info["words"].as_array_mut().into_iter().flatten() {
        if let Some(id) = word[0].as_i64() {
            let far = doc as i64 * APART;
            word[0] = if id < 0 { id - far } else { id + far }.into();
        }
    }
    lower(&mut info["words"], &[2], shift);
}
/// Take from each picture the rows that show.
fn join(parts: &[Part], shown: &mut [(Value, Vec<u8>)], w: i64, h: i64) -> Vec<u8> {
    if let ([part], [(_, rgba)]) = (parts, &mut *shown)
        && part.shift == 0
    {
        return std::mem::take(rgba);
    }
    let row = w as usize * 4;
    let mut out = Vec::with_capacity(row * h as usize);
    for (part, (_, rgba)) in parts.iter().zip(shown) {
        for y in part.top.max(0)..part.until {
            // Below the end of the book there is only paper, as in the last row.
            let from = (y - part.shift).clamp(0, h - 1) as usize * row;
            out.extend_from_slice(&rgba[from..from + row]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        process::{Child, ChildStdin, ChildStdout, Stdio},
    };

    const W: usize = 500;
    const H: usize = 400;
    struct Book {
        child: Child,
        input: ChildStdin,
        output: ChildStdout,
        flow: Flow,
        section: usize,
        anchor: i64,
        shift: i64,
    }
    impl Drop for Book {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    fn sections() -> Vec<Destination> {
        [
            ("one.xhtml", ""),
            ("two.xhtml", ""),
            ("art.xhtml", ""),
            ("broken.xhtml", ""),
            ("three.xhtml", "a"),
            ("three.xhtml", "b"),
            ("end.xhtml", ""),
        ]
        .map(|(path, id)| (path.into(), id.into(), String::new()))
        .into()
    }
    impl Book {
        fn open() -> Option<Self> {
            let path = hanni_desktop::catalog::helpers::layout()?;
            let mut child = hanni_desktop::helper_command(path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut input = child.stdin.take().unwrap();
            let output = child.stdout.take().unwrap();
            let page = |name: &str, lines: usize| {
                let text: String = (0..lines)
                    .map(|i| {
                        let id = ["a", "b"].get(i / 9).filter(|_| i % 9 == 0);
                        let id = id.map_or(String::new(), |id| format!(" id=\"{id}\""));
                        format!("<p{id}>{name} {i} some words that wrap around the narrow page</p>")
                    })
                    .collect();
                format!(
                    "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body>{text}</body></html>"
                )
            };
            let art = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body><div><img src=\"art.svg\"/></div></body></html>";
            let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"300\" height=\"400\"><rect width=\"300\" height=\"400\" fill=\"teal\"/><circle cx=\"150\" cy=\"200\" r=\"90\" fill=\"#a0b0c0\"/></svg>";
            let files = [
                ("one.xhtml", page("first", 14)),
                ("two.xhtml", page("second", 2)),
                ("art.xhtml", art.into()),
                ("art.svg", svg.into()),
                ("three.xhtml", page("third", 18)),
                ("end.xhtml", page("last", 1)),
            ];
            let mut put = |bytes: &[u8]| {
                input
                    .write_all(&(bytes.len() as u32).to_be_bytes())
                    .unwrap();
                input.write_all(bytes).unwrap();
            };
            let header = json!({"count": files.len(), "sections": sections()});
            put(header.to_string().as_bytes());
            for (name, text) in &files {
                put(name.as_bytes());
                put(text.as_bytes());
            }
            Some(Self {
                child,
                input,
                output,
                flow: Flow::new(&sections()),
                section: 0,
                anchor: 0,
                shift: 0,
            })
        }
        fn position(&self) -> i64 {
            let (place, _) = self.flow.place.as_ref().unwrap();
            (0..place.doc).map(|n| self.flow.heights[&n]).sum::<i64>() + place.pos
        }
        fn ask(&mut self, op: &str, delta: i64, more: Value) -> (Value, Vec<u8>) {
            let to = &sections()[self.section];
            let mut msg = json!({"op": op, "delta": delta, "section": self.section, "anchor": self.anchor,
                "shift": self.shift, "path": to.0, "fragment": to.1, "w": W, "h": H, "quote": "",
                "legacy": 0, "marks": [], "pick": null, "style": [0, 0, 20, 0, 0, 0, 1, 0]});
            for (name, value) in more.as_object().into_iter().flatten() {
                msg[name] = value.clone();
            }
            let (input, output) = (&mut self.input, &mut self.output);
            let (info, rgba) = self
                .flow
                .frame(&msg, &mut |msg| {
                    writeln!(input, "{msg}")?;
                    let out: &mut dyn Read = output;
                    Ok(hanni_desktop::catalog::publisher::read_frame(out, msg)?)
                })
                .unwrap();
            if op != "preview" {
                assert_eq!(rgba.len(), W * H * 4);
                self.section = info["section"].as_u64().unwrap() as usize;
                self.anchor = info["anchor"].as_i64().unwrap();
                self.shift = info["shift"].as_i64().unwrap();
            }
            (info, rgba)
        }
    }
    fn text(info: &Value) -> &str {
        info["text"].as_str().unwrap()
    }
    #[test]
    fn chapters_follow_each_other_without_a_seam() {
        let (Some(mut book), Some(mut again)) = (Book::open(), Book::open()) else {
            return;
        };
        let (mut info, mut rgba) = book.ask("start", 0, json!({}));
        assert_eq!(info["top"], true);
        let (mut joined, mut seen, mut trail) = (0, vec![0], vec![rgba.clone()]);
        const STEP: usize = 90;
        while info["bottom"] != true {
            let before = rgba;
            (info, rgba) = book.ask("scroll", STEP as i64, json!({}));
            let parts = &book.flow.place.as_ref().unwrap().0.parts;
            let moved = book.position() - ((trail.len() - 1) * STEP) as i64;
            assert!((1..=STEP as i64).contains(&moved), "{moved}: {parts:?}");
            if info["bottom"] != true {
                assert_eq!(moved, STEP as i64, "{parts:?}");
            }
            for pair in parts.windows(2) {
                assert_eq!(pair[0].until, pair[1].top, "{parts:?}");
            }
            // Compare at the measured offset. Rounding an antialiased edge can
            // change a channel by one, irrespective of how many edges are visible.
            for (i, (&a, &b)) in before[moved as usize * W * 4..]
                .iter()
                .zip(&rgba)
                .enumerate()
            {
                assert!(
                    a.abs_diff(b) <= 1,
                    "pixel ({}, {}) channel {}: {a} vs {b}, {parts:?}",
                    i / 4 % W,
                    i / 4 / W,
                    i % 4
                );
            }
            joined += usize::from(parts.len() > 1);
            if seen.last() != Some(&book.section) {
                seen.push(book.section);
            }
            // Closing the book here and opening it gives the same screen.
            (again.section, again.anchor, again.shift) = (book.section, book.anchor, book.shift);
            again.flow.place = None;
            assert!(again.ask("layout", 0, json!({})).1 == rgba, "{info}");
            trail.push(rgba.clone());
        }
        assert!(joined > 5, "{joined}");
        assert!(text(&info).contains("last 0"), "{info}");
        assert_eq!(seen, [0, 1, 2, 4, 5]);
        // More of the same does nothing, and the way back shows the same screens.
        assert!(book.ask("scroll", 500, json!({})).1 == rgba);
        let up = trail.len() - 2;
        for i in (0..up).rev() {
            let step = book.position() - (i * STEP) as i64;
            assert!(book.ask("scroll", -step, json!({})).1 == trail[i], "{i}");
        }
    }

    #[test]
    fn marks_and_selections_belong_to_their_chapter() {
        let Some(mut book) = Book::open() else {
            return;
        };
        // The second chapter begins half way down the screen.
        book.section = 1;
        book.ask("start", 0, json!({}));
        let marks = json!([[0, 8, 1, 1], [0, 7, 2, 0]]);
        let (info, _) = book.ask("scroll", -(H as i64) / 2, json!({"marks": marks}));
        assert_eq!(info["section"], 0);
        assert!(text(&info).contains("first 13") && text(&info).contains("second 1"));
        assert!(text(&info).contains("\n\nsecond 0"));
        let visible = info["visible"].as_array().unwrap();
        assert_eq!(visible.len(), 1, "{visible:?}");
        assert_eq!((&visible[0][0], &visible[0][3]), (&json!(0), &json!(1)));
        let line: Vec<f64> = serde_json::from_value(visible[0][2][0].clone()).unwrap();
        assert!(line[1] > H as f64 / 2., "{line:?}");
        let ids: std::collections::HashSet<_> = info["words"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w[0].as_i64())
            .collect();
        assert_eq!(ids.len(), info["words"].as_array().unwrap().len());
        // From the second chapter up into the first: it stays in the one where it began.
        let pick = json!([line[0] + 60., line[1] + 9., line[0], 5.]);
        let (moving, _) = book.ask("preview", 0, json!({"pick": pick}));
        let (info, _) = book.ask("select", 0, json!({"pick": pick, "marks": marks}));
        assert_eq!(moving["boxes"], info["boxes"]);
        assert_eq!(moving["selection"], info["selection"]);
        assert_eq!(info["pickPage"], 1);
        assert!(
            info["selection"][2].as_str().unwrap().starts_with("second"),
            "{info}"
        );
        assert_eq!(info["boxes"][0][1], line[1]);
    }

    #[test]
    fn contents_and_other_ways_to_read_keep_the_place() {
        let Some(mut book) = Book::open() else {
            return;
        };
        // The last chapter is too short to fill the screen, but still goes to the top.
        book.section = 6;
        let (end, page) = book.ask("start", 0, json!({}));
        assert_eq!((&end["section"], &end["bottom"]), (&json!(6), &json!(true)));
        assert!(text(&end).starts_with("last 0"));
        assert!(book.ask("scroll", 40, json!({})).1 == page);
        assert!(book.ask("refresh", 0, json!({})).1 == page);
        book.section = 5;
        let (second, _) = book.ask("start", 0, json!({}));
        assert_eq!(second["section"], 5);
        assert!(text(&second).starts_with("third 9"), "{second}");
        for more in [
            json!({"style": [0, 1, 20, 0, 0, 0, 1, 0]}),
            json!({"style": [0, 0, 28, 0, 0, 0, 1, 0]}),
        ] {
            let anchor = book.anchor;
            let (info, _) = book.ask("layout", 0, more);
            assert!(text(&info).contains("third 9"), "{info}");
            assert_eq!(book.anchor, anchor);
        }
        let (info, _) = book.ask("last", 0, json!({}));
        assert!(text(&info).contains("third 17"), "{info}");
    }
}
