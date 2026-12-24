//! Carries a page from its old layout to the new one when the reader changes width or style.
// Both pages are already drawn. Only pieces of those two bitmaps move, on the GPU; the book is
// never laid out again for an intermediate width.
use rune::{Anim, Curve, Easing, El, Pixels, PixelsWrap, Transition, Tx, el};
use serde_json::Value;
use std::collections::HashMap;

const TRAVEL: f32 = 0.34;
const EASE: Easing = Easing::cubic(0.25, 0.8, 0.25, 1.);
/// Seconds for the real page to become solid over the pieces of text. Removing them any
/// sooner shows it half transparent.
const SETTLE: f64 = 0.6;

type Rect = [f32; 4];

/// What the renderer said about a drawn page: text offsets or page numbers, and where they are.
pub struct Drawn {
    pub size: [u32; 2],
    /// The very image on screen: a copy would be missing until the GPU has it.
    pixels: Pixels,
    rgba: Vec<u8>,
    boxes: Vec<(i64, Rect)>,
}
impl Drawn {
    /// `rgba` is only needed to take text apart.
    pub fn new(size: [u32; 2], pixels: Pixels, rgba: Vec<u8>, info: &Value) -> Self {
        let boxes = info["words"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let n = |i: usize| v[i].as_f64().map(|n| n as f32);
                Some((v[0].as_i64()?, [n(1)?, n(2)?, n(3)?, n(4)?]))
            })
            .filter(|(_, r)| r[2] > 0. && r[3] > 0.)
            .collect();
        Self {
            size,
            pixels,
            rgba,
            boxes,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Move,
    In,
    Out,
}
/// One rectangle of a bitmap. It rests at its own place on the new page, or leaves from its
/// place on the old one. `shift` and `scale` are the far end of that trip.
struct Piece {
    kind: Kind,
    old: bool,
    rect: Rect,
    shift: [f32; 2],
    scale: f32,
}
/// Where a whole page is drawn: offset, then scale around its corner.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Pose {
    shift: [f32; 2],
    scale: f32,
}
impl Pose {
    const REST: Self = Self {
        shift: [0.; 2],
        scale: 1.,
    };
    /// The pose of a piece at `corner` once its whole page is drawn in this one.
    fn carry(self, corner: [f32; 2], piece: Self) -> Self {
        Self {
            shift: [0, 1]
                .map(|i| self.scale * (corner[i] + piece.shift[i]) + self.shift[i] - corner[i]),
            scale: self.scale * piece.scale,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Ready,
    Moving,
    Settling,
}
pub struct Motion {
    /// A motion that replaces another has to be mounted, and so started, on its own.
    id: uuid::Uuid,
    old: Pixels,
    new: Pixels,
    /// The old page as it was on screen.
    page: Pixels,
    fixed: bool,
    /// How the new page as a whole starts, and where the old one already was.
    lead: Pose,
    from: Pose,
    sizes: [[u32; 2]; 2],
    pieces: Vec<Piece>,
    stage: Stage,
    due: f64,
}

/// The page without its paper: exactly the same picture once drawn over `paper` again.
fn ink(rgba: &[u8], paper: u32) -> Vec<u8> {
    let paper = [16, 8, 0].map(|n| (paper >> n & 255) as i32);
    let mut out = vec![0; rgba.len()];
    for (from, to) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0)
    {
        let color = [0, 1, 2].map(|i| i32::from(from[i]));
        if color == paper {
            continue;
        }
        let alpha = (0..3)
            .map(|i| {
                let (d, room) = if color[i] > paper[i] {
                    (color[i] - paper[i], 255 - paper[i])
                } else {
                    (paper[i] - color[i], paper[i].max(1))
                };
                (d * 255 + room - 1) / room
            })
            .max()
            .unwrap_or(0)
            .clamp(1, 255);
        for i in 0..3 {
            to[i] = (paper[i] + (color[i] - paper[i]) * 255 / alpha).clamp(0, 255) as u8;
        }
        to[3] = alpha as u8;
    }
    out
}

fn middle(mut values: Vec<f32>) -> f32 {
    if values.is_empty() {
        return 0.;
    }
    values.sort_unstable_by(f32::total_cmp);
    values[values.len() / 2]
}

/// Whole pixels, so a piece at rest matches the page exactly.
fn outline([x, y, w, h]: Rect, size: [u32; 2]) -> Option<Rect> {
    let [width, height] = size.map(|v| v as f32);
    let (left, top) = ((x.floor() - 1.).max(0.), y.floor().max(0.));
    let (right, bottom) = ((x + w).ceil() + 1., (y + h).ceil());
    let (right, bottom) = (right.min(width), bottom.min(height));
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

fn drift(old: &Drawn, new: &Drawn) -> [f32; 2] {
    let before: HashMap<_, _> = old.boxes.iter().copied().collect();
    [0, 1].map(|i| {
        middle(
            new.boxes
                .iter()
                .filter_map(|(id, n)| Some(n[i] - before.get(id)?[i]))
                .collect(),
        )
        .round()
    })
}

fn pieces(old: &Drawn, new: &Drawn) -> Vec<Piece> {
    let before: HashMap<_, _> = old.boxes.iter().copied().collect();
    let after: HashMap<_, _> = new.boxes.iter().copied().collect();
    // How the page moves as a whole, for what has no place on the other one.
    let drift = drift(old, new);
    // A word that jumps to another line would cross the text of its neighbors.
    let far = (new.size[0] as f32 * 0.2).min(180.);
    let stays = |o: &Rect, n: &Rect| (n[0] - o[0] - drift[0]).abs() <= far;

    let mut out: Vec<Piece> = vec![];
    let mut add = |piece: Piece| {
        // Neighbors that travel together are one piece: usually a whole line.
        if let Some(last) = out.last_mut()
            && last.kind == piece.kind
            && last.old == piece.old
            && last.scale == 1.
            && piece.scale == 1.
            && last.shift == piece.shift
            && last.rect[1] == piece.rect[1]
            && last.rect[3] == piece.rect[3]
            && piece.rect[0] >= last.rect[0]
            && piece.rect[0] <= last.rect[0] + last.rect[2] + last.rect[3] * 2.
        {
            last.rect[2] = last.rect[2].max(piece.rect[0] + piece.rect[2] - last.rect[0]);
        } else {
            out.push(piece);
        }
    };
    for (id, o) in &old.boxes {
        if after.get(id).is_none_or(|n| !stays(o, n))
            && let Some(rect) = outline(*o, old.size)
        {
            add(Piece {
                kind: Kind::Out,
                old: true,
                rect,
                shift: drift,
                scale: 1.,
            });
        }
    }
    for (id, n) in &new.boxes {
        let Some(rect) = outline(*n, new.size) else {
            continue;
        };
        let piece = match before.get(id) {
            Some(o) if stays(o, n) => {
                let scale = o[3] / n[3];
                let scale = if (scale - 1.).abs() < 0.02 { 1. } else { scale };
                let shift = [0, 1].map(|i| {
                    let shift = (rect[i] - n[i]) * scale + o[i] - rect[i];
                    if scale == 1. { shift.round() } else { shift }
                });
                Piece {
                    kind: Kind::Move,
                    old: false,
                    rect,
                    shift,
                    scale,
                }
            }
            _ => Piece {
                kind: Kind::In,
                old: false,
                rect,
                shift: drift.map(|v| -v),
                scale: 1.,
            },
        };
        add(piece);
    }
    out
}

/// A comic or PDF page: both drawings travel together, the sharp one on top.
fn pages(old: &Drawn, new: &Drawn) -> Vec<Piece> {
    let Some((o, n)) = new.boxes.iter().find_map(|(id, n)| {
        let (_, o) = old.boxes.iter().find(|b| b.0 == *id)?;
        Some((o, n))
    }) else {
        return vec![];
    };
    let scale = o[2] / n[2];
    let whole = |size: [u32; 2]| [0., 0., size[0] as f32, size[1] as f32];
    let before = |kind| Piece {
        kind,
        old: true,
        rect: whole(old.size),
        shift: [0, 1].map(|i| n[i] - o[i] / scale),
        scale: 1. / scale,
    };
    let after = Piece {
        kind: Kind::Move,
        old: false,
        rect: whole(new.size),
        shift: [0, 1].map(|i| o[i] - n[i] * scale),
        scale,
    };
    // The old drawing stays below for what the new one does not reach yet.
    let mut all = vec![before(Kind::Move), after];
    if (scale - 1.).abs() > 1e-3 {
        // Scaling softens fine tones. Give way to the new drawing gradually.
        all.push(before(Kind::Out));
    }
    all
}

impl Motion {
    pub fn new(old: &Drawn, new: &Drawn, fixed: bool, paper: u32) -> Option<Self> {
        let pieces = if fixed {
            pages(old, new)
        } else {
            pieces(old, new)
        };
        if pieces
            .iter()
            .all(|p| p.kind == Kind::Move && p.scale == 1. && p.shift.iter().all(|v| v.abs() < 0.5))
        {
            return None;
        }
        let bitmap = |d: &Drawn| {
            if fixed {
                d.pixels.clone()
            } else {
                Pixels::from_rgba(d.size[0], d.size[1], ink(&d.rgba, paper))
            }
        };
        let lead = match pieces.iter().find(|p| !p.old) {
            Some(p) if fixed => Pose {
                shift: p.shift,
                scale: p.scale,
            },
            _ => Pose {
                shift: drift(old, new).map(|v| -v),
                scale: 1.,
            },
        };
        Some(Self {
            id: uuid::Uuid::new_v4(),
            old: bitmap(old),
            new: bitmap(new),
            page: old.pixels.clone(),
            fixed,
            lead,
            from: Pose::REST,
            sizes: [old.size, new.size],
            pieces,
            stage: Stage::Ready,
            due: 0.,
        })
    }
    #[cfg(test)]
    pub fn piece(&self, i: usize) -> String {
        format!("piece-{}-{i}", self.id)
    }
    /// Whether the real page is drawn already, over the pieces.
    pub fn settling(&self) -> bool {
        self.stage == Stage::Settling
    }
    /// Start where an unfinished motion has the page, instead of where it was going.
    pub fn follow(&mut self, last: &Self, now: f64) {
        let left = match last.stage {
            Stage::Ready => 1.,
            Stage::Moving => {
                let time = 1. - (last.due - now) as f32 / TRAVEL;
                1. - EASE.eval(time.clamp(0., 1.))
            }
            Stage::Settling => 0.,
        };
        let start = last.from.carry([0.; 2], last.lead);
        self.from = Pose {
            shift: start.shift.map(|v| v * left),
            scale: 1. + (start.scale - 1.) * left,
        };
    }
    /// The old page is on screen as pieces: let them go.
    pub fn start(&mut self, tx: &mut Tx) {
        if self.stage == Stage::Ready {
            self.stage = Stage::Moving;
            self.due = tx.clock() + f64::from(TRAVEL);
            tx.wake_at(self.due);
            tx.animated();
        }
    }
    /// Whether anything changed, and whether the motion is over.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> (bool, bool) {
        if self.stage == Stage::Ready || now < self.due {
            return (false, false);
        }
        // A whole page ends exactly as the real one. Text still lacks lines and borders.
        if self.stage == Stage::Moving && !self.fixed {
            self.stage = Stage::Settling;
            self.due = now + SETTLE;
            tx.wake_at(self.due);
            tx.animated();
            return (true, false);
        }
        tx.instant();
        (true, true)
    }
    pub fn view(&self) -> El {
        let [w, h] = [0, 1].map(|i| self.sizes[0][i].max(self.sizes[1][i]) as f32);
        // The old page can be wider than the new one; what is past it goes under the panel.
        let mut all = el()
            .key(format!("motion-{}", self.id))
            .absolute(0., 0.)
            .size(w, h)
            .clip_soft(0.)
            .a11y_hidden()
            .transition(Transition::none());
        let started = self.stage != Stage::Ready;
        let travel: Anim = Curve::tween(TRAVEL, EASE).into();
        for (i, p) in self.pieces.iter().enumerate() {
            let (pixels, size) = if p.old {
                (&self.old, self.sizes[0])
            } else {
                (&self.new, self.sizes[1])
            };
            let [x, y, w, h] = p.rect;
            // Pieces of the old page rest where the trip starts, the new ones where it ends.
            let mut pose = if p.old == started {
                Pose {
                    shift: p.shift,
                    scale: p.scale,
                }
            } else {
                Pose::REST
            };
            if !started {
                pose = self.from.carry([x, y], pose);
            }
            let mut piece = el()
                .key(format!("piece-{}-{i}", self.id))
                .absolute(x, y)
                .size(w, h)
                .origin(0., 0.)
                .pixels_wrap(
                    pixels,
                    [-x, -y, size[0] as f32, size[1] as f32],
                    PixelsWrap::Extend,
                )
                .offset_motion(travel)
                .scale_motion(travel)
                .transition(Transition::none());
            if pose != Pose::REST {
                piece = piece.offset(pose.shift[0], pose.shift[1]).scale(pose.scale);
            }
            // Between two pixels, screentones and small letters blur and sharpen again on
            // every frame.
            if p.scale == 1. && self.from.scale == 1. {
                piece = piece.motion_snaps();
            }
            if p.kind != Kind::Move {
                let shown = (p.kind == Kind::In) == started;
                // New words are readable by the time the rest is almost in place.
                let fade: Anim = if p.kind == Kind::In {
                    travel
                } else {
                    Curve::tween(0.14, Easing::Linear).into()
                };
                piece = piece
                    .opacity(if shown { 1. } else { 0. })
                    .opacity_motion(fade);
            }
            all = all.child(piece);
        }
        if !started && !self.fixed {
            // The pieces are new to the GPU. Until they arrive the page itself covers them:
            // drawn twice, letters look bold.
            let [w, h] = self.sizes[0].map(|v| v as f32);
            all = all.child(
                el().key(format!("page-{}", self.id))
                    .absolute(0., 0.)
                    .size(w, h)
                    .origin(0., 0.)
                    .offset(self.from.shift[0], self.from.shift[1])
                    .scale(self.from.scale)
                    .pixels(&self.page)
                    .transition(Transition::none()),
            );
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn drawn(width: u32, words: Value) -> Drawn {
        let size = [width, 200];
        Drawn::new(
            size,
            Pixels::new(),
            vec![255; (width * 200 * 4) as usize],
            &json!({ "words": words }),
        )
    }

    #[test]
    fn lines_travel_whole_and_wrapped_words_fade() {
        let old = drawn(
            600,
            json!([
                [0, 100, 10, 40, 20],
                [5, 150, 10, 40, 20],
                [9, 400, 10, 40, 20]
            ]),
        );
        let new = drawn(
            400,
            json!([
                [0, 20, 10, 40, 20],
                [5, 70, 10, 40, 20],
                [9, 20, 40, 40, 20]
            ]),
        );
        let all = pieces(&old, &new);
        let kinds: Vec<_> = all.iter().map(|p| p.kind).collect();
        assert_eq!(kinds, [Kind::Out, Kind::Move, Kind::In]);
        assert_eq!(all[1].rect, [19., 10., 92., 20.]);
        assert_eq!(all[1].shift, [80., 0.]);
        assert!(Motion::new(&old, &old, false, 0xffffff).is_none());
    }

    #[test]
    fn pages_scale_between_both_places() {
        let old = drawn(600, json!([[3, 100, 0, 400, 200]]));
        let new = drawn(300, json!([[3, 50, 50, 200, 100]]));
        let all = pages(&old, &new);
        // Each drawing starts or ends exactly over the other.
        assert_eq!((all[1].scale, all[1].shift), (2., [0., -100.]));
        assert_eq!((all[0].scale, all[0].shift), (0.5, [0., 50.]));
        assert!(pages(&old, &drawn(300, json!([[4, 0, 0, 9, 9]]))).is_empty());
    }

    #[test]
    fn an_interrupted_motion_goes_on_from_where_it_was() {
        let wide = drawn(600, json!([[3, 100, 0, 400, 200]]));
        let slim = drawn(300, json!([[3, 50, 50, 200, 100]]));
        let mut first = Motion::new(&wide, &slim, true, 0).unwrap();
        (first.stage, first.due) = (Stage::Moving, 10.);
        let mut back = Motion::new(&slim, &wide, true, 0).unwrap();
        // Barely started: the page is still almost at its wide place.
        back.follow(&first, 10. - f64::from(TRAVEL));
        assert_eq!(back.from, first.lead);
        let piece = &back.pieces[1];
        let start = back.from.carry(
            [0.; 2],
            Pose {
                shift: piece.shift,
                scale: piece.scale,
            },
        );
        assert!((start.scale - 1.).abs() < 1e-4, "{start:?}");
        assert!(start.shift.iter().all(|v| v.abs() < 1e-3), "{start:?}");
        back.follow(&first, 10.);
        assert_eq!(back.from, Pose::REST);
    }

    #[test]
    fn ink_over_the_paper_is_the_same_page() {
        let paper = 0xf6ead1;
        let page = [
            [0xf6, 0xea, 0xd1, 255],
            [57, 47, 33, 255],
            [150, 140, 125, 255],
            [255, 225, 132, 255],
            [0, 0, 255, 255],
        ];
        let out = ink(page.as_flattened(), paper);
        assert_eq!(out[3], 0);
        for (page, ink) in page.iter().zip(out.as_chunks::<4>().0) {
            for i in 0..3 {
                let under = (paper >> (16 - 8 * i) & 255) as f32;
                let a = f32::from(ink[3]) / 255.;
                let mixed = f32::from(ink[i]) * a + under * (1. - a);
                assert!(
                    (mixed - f32::from(page[i])).abs() <= 1.5,
                    "{page:?} {ink:?}"
                );
            }
        }
    }
}
