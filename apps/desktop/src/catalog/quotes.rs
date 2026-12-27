//! Find a quote in the words of a page read by another text engine, which can split words, order
//! lines and write signs in another way.
use super::notebook::fold;
use unicode_normalization::UnicodeNormalization;

/// Shorter pieces of a quote are everywhere, so they only count beside a longer one.
const PIECE: usize = 4;
const NEAR: usize = 4;
/// Comparisons before giving up. A long paragraph in a full page needs about 20 million.
const WORK: usize = 400_000_000;

/// Letters and numbers only, without case, accents or ligatures.
fn letters(text: &str) -> impl Iterator<Item = char> {
    text.nfkd().flat_map(fold).filter(|c| c.is_alphanumeric())
}

/// Where `quote` is in `words` joined by one space, as ranges of UTF-16 offsets. Of several copies
/// it takes the one closest to `near`. Empty if most of the quote is not there.
pub fn locate(quote: &str, near: i32, words: &[&str]) -> Vec<(i32, i32)> {
    let quote: Vec<char> = letters(quote).collect();
    let mut page = Vec::new();
    let mut origin = Vec::new();
    let mut offsets = Vec::with_capacity(words.len());
    let mut expected = 0;
    let mut end = -1;
    for (i, word) in words.iter().enumerate() {
        let start = end + 1;
        end = start + word.encode_utf16().count() as i32;
        offsets.push((start, end));
        if start <= near {
            expected = page.len();
        }
        page.extend(letters(word));
        origin.resize(page.len(), i);
    }
    if quote.is_empty() || page.is_empty() {
        return vec![];
    }

    let mut used = vec![false; page.len()];
    // Start in the quote, start in the page and length.
    let mut pieces: Vec<(usize, usize, usize)> = vec![];
    let mut todo = vec![(0, quote.len())];
    let mut work = 0;
    while let Some((low, high)) = todo.pop() {
        work += (high - low) * page.len();
        if low == high || work > WORK {
            continue;
        }
        // How far the page is from where the closest piece says that this part of the quote goes.
        let distance = |at: usize, place: usize| {
            pieces
                .iter()
                .min_by_key(|piece| piece.0.abs_diff(at))
                .map_or(place.abs_diff(expected + at), |piece| {
                    (place + piece.0).abs_diff(piece.1 + at)
                })
        };
        // The longest text that both share. `runs` has how many letters match up to each one.
        let mut runs = vec![0; page.len()];
        let mut best = (0, 0, 0);
        let mut far = usize::MAX;
        for (at, letter) in quote.iter().enumerate().take(high).skip(low) {
            for place in (0..page.len()).rev() {
                let run = if page[place] != *letter || used[place] {
                    0
                } else if place == 0 || at == low {
                    1
                } else {
                    runs[place - 1] + 1
                };
                runs[place] = run;
                if run == 0 || run < best.2 {
                    continue;
                }
                let (from, to) = (at + 1 - run, place + 1 - run);
                let away = distance(from, to);
                if run > best.2 || away < far {
                    best = (from, to, run);
                    far = away;
                }
            }
        }
        let (at, place, len) = best;
        if len == 0 || len < PIECE.min(quote.len()) && (pieces.is_empty() || far > NEAR) {
            continue;
        }
        used[place..place + len].fill(true);
        pieces.push(best);
        todo.extend([(low, at), (at + len, high)]);
    }

    if pieces.iter().map(|piece| piece.2).sum::<usize>() * 2 < quote.len() {
        return vec![];
    }
    let mut found: Vec<usize> = (0..page.len())
        .filter(|&i| used[i])
        .map(|i| origin[i])
        .collect();
    found.dedup();
    found
        .chunk_by(|a, b| a + 1 == *b)
        .map(|run| (offsets[run[0]].0, offsets[run[run.len() - 1]].1))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(quote: &str, near: i32, page: &str) -> Vec<String> {
        let words: Vec<_> = page.split(' ').collect();
        let text: Vec<u16> = page.encode_utf16().collect();
        locate(quote, near, &words)
            .into_iter()
            .map(|(a, b)| String::from_utf16_lossy(&text[a as usize..b as usize]))
            .collect()
    }

    #[test]
    fn finds_words_split_or_written_in_another_way() {
        let page = "😀 1 SECTION One: the ﬁrst café, x2 and more";
        assert_eq!(
            found("S ECTION One : the first cafe\u{301}", 4, page),
            ["SECTION One: the ﬁrst café,"]
        );
        assert_eq!(found("x 2 and", 30, page), ["x2 and"]);
    }

    #[test]
    fn takes_the_closest_copy() {
        let words = ["the", "end", "of", "the", "end"];
        assert_eq!(locate("end", 5, &words), [(4, 7)]);
        assert_eq!(locate("end", 14, &words), [(15, 18)]);
        assert_eq!(locate("of", 0, &words), [(8, 10)]);
    }

    #[test]
    fn follows_lines_in_another_order() {
        assert_eq!(
            found(
                "left column right column",
                0,
                "right column middle left column"
            ),
            ["right column", "left column"]
        );
    }

    #[test]
    fn does_not_guess_a_missing_quote() {
        assert!(
            found(
                "something else entirely",
                0,
                "a page about rivers and boats"
            )
            .is_empty()
        );
        assert!(found("— …", 0, "a page — … here").is_empty());
        assert!(locate("quote", 0, &[]).is_empty());
    }
}
