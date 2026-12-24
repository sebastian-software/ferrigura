//! Mermaid's line wrapping for SVG labels, ported from `splitLineToFitWidth` and `splitWordToFitWidth`
//! in `packages/mermaid/src/rendering-util/splitText.ts`, and from `createFormattedText` in
//! `createText.ts`.
//!
//! A line is a list of words, each set in its own face, so bold and italic words from Markdown are
//! measured in the face they are drawn in. A line is measured as the reference measures it: one
//! `tspan` per word, every word after the first with a leading space. A line that fits is kept
//! whole; otherwise the words are packed greedily, and a word that does not fit on an empty line is
//! split into grapheme clusters, each line taking at least one grapheme. Whatever the caller
//! measures with is passed in as `fits`, so the same algorithm serves the spec tests (which count
//! characters) and the label layout (which measures text).

use std::collections::VecDeque;

use unicode_segmentation::UnicodeSegmentation;

use crate::error::TextError;
use crate::fonts::Face;
use crate::format::TextFormat;
use crate::measure::{layout_width, measure};

/// A word of a line: its text, the face it is set in, and its format.
#[derive(Debug, Clone)]
pub struct Word<'a> {
    /// The text of the word. Wrapping splits it into graphemes, and it is measured as the caller
    /// shows it.
    pub text: String,
    /// The face the word is set in.
    pub face: &'a Face,
    /// The word's place on the line and its lines. A sub- or superscript word is measured at its
    /// smaller size ([`TextFormat::size`]); the parts of a split word keep the format.
    pub format: TextFormat,
}

impl<'a> Word<'a> {
    /// A word on the baseline without lines.
    #[must_use]
    pub fn new(text: impl Into<String>, face: &'a Face) -> Self {
        Self {
            text: text.into(),
            face,
            format: TextFormat::PLAIN,
        }
    }

    /// A word with the face and format of this one and other text.
    #[must_use]
    pub fn with_text(&self, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            face: self.face,
            format: self.format,
        }
    }
}

/// `splitTextToChars` in `splitText.ts`: the grapheme clusters of `text`.
#[must_use]
pub fn split_text_to_chars(text: &str) -> Vec<&str> {
    text.graphemes(true).collect()
}

/// `splitLineToWords` in `splitText.ts`: the word segments of `text` by Unicode word boundaries,
/// where the spaces between words are segments of their own.
#[must_use]
pub fn split_line_to_words(text: &str) -> Vec<&str> {
    text.split_word_bounds().collect()
}

/// The width of a line of words: each word is measured in its face at `size` pixels (a sub- or
/// superscript word at its smaller size), every word after the first with a leading space, as the reference measures its `tspan`s, and each word's
/// width is snapped as Chromium lays it out ([`layout_width`]), so the sum is the reference's
/// `getComputedTextLength`. `shown` gives the
/// text a word is drawn with, which can differ from its text (the reference decodes entities
/// before it measures).
///
/// # Errors
///
/// Returns the first error [`measure`] reports for a word.
pub fn measure_words(
    words: &[Word],
    size: f64,
    shown: impl Fn(&str) -> String,
) -> Result<f64, TextError> {
    measure_words_dyn(words, size, &shown)
}

fn measure_words_dyn(
    words: &[Word],
    size: f64,
    shown: &dyn Fn(&str) -> String,
) -> Result<f64, TextError> {
    let mut total = 0.0;
    for (index, word) in words.iter().enumerate() {
        let shown = shown(&word.text);
        let text = if index == 0 {
            shown
        } else {
            format!(" {shown}")
        };
        total += layout_width(measure(
            word.face,
            &text,
            word.format.size(word.face, size)?,
        )?);
    }
    Ok(total)
}

/// `splitWordToFitWidth` in `splitText.ts`: the longest prefix of `word`, in whole graphemes, that
/// `fits` accepts as a line of its own, and the rest. A first grapheme that does not fit is kept
/// anyway, so the split always makes progress.
///
/// # Errors
///
/// Returns the first error `fits` reports.
pub fn split_word_to_fit_width<'a, F>(
    word: &Word<'a>,
    fits: &mut F,
) -> Result<(Word<'a>, Word<'a>), TextError>
where
    F: FnMut(&[Word]) -> Result<bool, TextError>,
{
    split_word_to_fit_width_dyn(word, fits)
}

type WordPredicate<'a> = dyn FnMut(&[Word]) -> Result<bool, TextError> + 'a;

fn split_word_to_fit_width_dyn<'a>(
    word: &Word<'a>,
    fits: &mut WordPredicate<'_>,
) -> Result<(Word<'a>, Word<'a>), TextError> {
    let (used, _) = fit_word_prefix(&word.text, word, fits)?;
    let rest = word.with_text(&word.text[used.text.len()..]);
    Ok((used, rest))
}

/// Returns the first line of the word, in the face and format of `like`, and whether the entire
/// input fit.
fn fit_word_prefix<'a>(
    text: &str,
    like: &Word<'a>,
    fits: &mut WordPredicate<'_>,
) -> Result<(Word<'a>, bool), TextError> {
    let mut used = like.with_text(String::new());
    for grapheme in text.graphemes(true) {
        let prev_len = used.text.len();
        used.text.push_str(grapheme);
        if !fits(std::slice::from_ref(&used))? {
            // The first grapheme does not fit, but it is kept: a line holds at least one.
            if prev_len > 0 {
                used.text.truncate(prev_len);
            }
            return Ok((used, false));
        }
    }
    Ok((used, true))
}

/// The parts a word too wide for a line is split into, by the rule of [`split_line_to_fit_width`]:
/// each the longest one `fits` accepts, in whole graphemes and at least one. Tells whether `fits`
/// accepts the last part, which following words can then share a line with; it is measured last.
///
/// # Errors
///
/// Returns the first error `fits` reports.
pub fn split_wide_word<'t>(
    text: &'t str,
    fits: &mut dyn FnMut(&str) -> Result<bool, TextError>,
) -> Result<(Vec<&'t str>, bool), TextError> {
    let mut parts = Vec::new();
    let mut rest = text;
    let mut last_fits = false;
    while !rest.is_empty() {
        let mut end = 0;
        last_fits = true;
        for grapheme in rest.graphemes(true) {
            let next = end + grapheme.len();
            last_fits = fits(&rest[..next])?;
            if !last_fits {
                if end == 0 {
                    end = next;
                }
                break;
            }
            end = next;
        }
        parts.push(&rest[..end]);
        rest = &rest[end..];
    }
    Ok((parts, last_fits))
}

/// `splitLineToFitWidth` in `splitText.ts`: packs the words of a line greedily into lines that
/// `fits` accepts. A word that does not fit on a line of its own is split by
/// [`split_word_to_fit_width`]. A joiner word that is a single space is taken as the space between
/// two words, and it is dropped where the line breaks, as the reference drops it.
/// Once a word starts splitting, each remaining line stops at the first non-fitting grapheme.
///
/// # Errors
///
/// Returns [`TextError::NewlineInLine`] if a word holds a newline, as the reference throws for
/// it, or the first error `fits` reports.
pub fn split_line_to_fit_width<'a, F>(
    line: &[Word<'a>],
    fits: &mut F,
) -> Result<Vec<Vec<Word<'a>>>, TextError>
where
    F: FnMut(&[Word]) -> Result<bool, TextError>,
{
    split_line_keeping_words_dyn(line, fits, None)
}

/// [`split_line_to_fit_width`] with an optional second test, `whole`: a word that does not fit on
/// a line of its own but that `whole` accepts stays one line instead of being split inside. A word
/// that `whole` rejects is split as before.
///
/// # Errors
///
/// As [`split_line_to_fit_width`], and the first error `whole` reports.
pub fn split_line_keeping_words<'a, F, G>(
    line: &[Word<'a>],
    fits: &mut F,
    whole: Option<&mut G>,
) -> Result<Vec<Vec<Word<'a>>>, TextError>
where
    F: FnMut(&[Word]) -> Result<bool, TextError>,
    G: FnMut(&[Word]) -> Result<bool, TextError>,
{
    let whole: Option<&mut WordPredicate<'_>> = whole.map(|f| f as &mut WordPredicate<'_>);
    split_line_keeping_words_dyn(line, fits, whole)
}

fn split_line_keeping_words_dyn<'a>(
    line: &[Word<'a>],
    fits: &mut WordPredicate<'_>,
    mut whole: Option<&mut WordPredicate<'_>>,
) -> Result<Vec<Vec<Word<'a>>>, TextError> {
    if line.iter().any(|word| word.text.contains('\n')) {
        return Err(TextError::NewlineInLine);
    }
    let mut words: VecDeque<Word> = line.iter().cloned().collect();
    let mut lines: Vec<Vec<Word>> = Vec::new();
    let mut new_line: Vec<Word> = Vec::new();
    let mut split_joiner = false;
    while let Some(first) = words.pop_front() {
        let is_split_joiner = std::mem::take(&mut split_joiner);
        let (joiner, next) = if first.text == " " {
            let next = words.pop_front().unwrap_or_else(|| first.with_text(" "));
            (Some(first), next)
        } else {
            (None, first)
        };

        let has_joiner = joiner.is_some();
        if let Some(joiner) = joiner {
            new_line.push(joiner);
        }
        new_line.push(next);
        let line_fits = fits(&new_line)?;
        let Some(next) = new_line.pop_if(|_| !line_fits) else {
            continue;
        };
        if has_joiner {
            new_line.pop();
        }

        if !new_line.is_empty() {
            // The word starts the next line; the joiner before it is dropped.
            lines.push(std::mem::take(&mut new_line));
            words.push_front(next);
        } else if !next.text.is_empty() {
            if let Some(whole) = whole.as_deref_mut()
                && !is_split_joiner
                && whole(std::slice::from_ref(&next))?
            {
                lines.push(vec![next]);
                continue;
            }
            let (first_part, _) = fit_word_prefix(&next.text, &next, fits)?;
            let mut rest = &next.text[first_part.text.len()..];
            lines.push(vec![first_part]);

            // Borrow the unconsumed text and measure only through the first failing grapheme
            // of each line. Measuring each complete suffix would reshape the same text repeatedly.
            while !rest.is_empty() {
                if rest == " " {
                    // This suffix is a joiner for the next word, just like an original space.
                    words.push_front(next.with_text(" "));
                    split_joiner = true;
                    break;
                }
                let (part, fits_entirely) = fit_word_prefix(rest, &next, fits)?;
                if fits_entirely {
                    // The remaining part fits, so following words can share its line.
                    new_line.push(part);
                    break;
                }
                rest = &rest[part.text.len()..];
                lines.push(vec![part]);
            }
        }
    }
    if !new_line.is_empty() {
        lines.push(new_line);
    }
    Ok(lines)
}

/// [`fit_line`] that keeps a word whole where `whole` accepts it (see [`split_line_keeping_words`]).
///
/// # Errors
///
/// As [`fit_line`].
pub fn fit_line_keeping_words<'a, F, G>(
    line: &[Word<'a>],
    mut fits: F,
    mut whole: G,
) -> Result<Vec<Vec<Word<'a>>>, TextError>
where
    F: FnMut(&[Word]) -> Result<bool, TextError>,
    G: FnMut(&[Word]) -> Result<bool, TextError>,
{
    fit_line_dyn(line, &mut fits, Some(&mut whole))
}

/// `createFormattedText` in `createText.ts`: a line that fits is kept as it is, including an empty
/// line, which fits every width; otherwise it is split by [`split_line_to_fit_width`].
///
/// # Errors
///
/// Returns the errors of [`split_line_to_fit_width`] and of `fits`.
pub fn fit_line<'a, F>(line: &[Word<'a>], mut fits: F) -> Result<Vec<Vec<Word<'a>>>, TextError>
where
    F: FnMut(&[Word]) -> Result<bool, TextError>,
{
    fit_line_dyn(line, &mut fits, None)
}

fn fit_line_dyn<'a>(
    line: &[Word<'a>],
    fits: &mut WordPredicate<'_>,
    whole: Option<&mut WordPredicate<'_>>,
) -> Result<Vec<Vec<Word<'a>>>, TextError> {
    if fits(line)? {
        return Ok(vec![line.to_vec()]);
    }
    split_line_keeping_words_dyn(line, fits, whole)
}

/// Wraps one line of text, with no line breaks in it, into lines no wider than `max_width` pixels,
/// as Mermaid does for SVG labels, with every word in `face`.
///
/// Words are the pieces between single spaces, so empty pieces disappear: leading, trailing and
/// repeated spaces are not kept in the wrapped lines. A text without words has no lines.
///
/// # Errors
///
/// Returns an error if the face cannot be shaped.
pub fn wrap_line(
    text: &str,
    face: &Face,
    size: f64,
    max_width: f64,
) -> Result<Vec<String>, TextError> {
    let words: Vec<Word> = text
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(|word| Word::new(word, face))
        .collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let lines = fit_line(&words, |line| {
        Ok(measure_words(line, size, str::to_owned)? <= max_width)
    })?;
    Ok(lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::fixture_face;
    use crate::fonts::{FontFamily, FontStyle, FontWeight};

    fn word(text: &str) -> Word<'static> {
        Word::new(
            text,
            fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal),
        )
    }

    #[test]
    fn split_word_in_place_handles_graphemes_empty_and_single_grapheme_overflow() {
        // Empty word stays empty.
        let mut fits_three = |w: &[Word]| Ok(w[0].text.chars().count() <= 3);
        let (first, rest) = split_word_to_fit_width(&word(""), &mut fits_three).unwrap();
        assert_eq!((first.text.as_str(), rest.text.as_str()), ("", ""));
        let (first, rest) = split_word_to_fit_width(&word("abcd"), &mut fits_three).unwrap();
        assert_eq!((first.text.as_str(), rest.text.as_str()), ("abc", "d"));

        // Multi-codepoint grapheme clusters are never split mid-cluster, and an oversized first
        // grapheme still makes progress.
        let (first, rest) =
            split_word_to_fit_width(&word("👍🏽e\u{301}z"), &mut |_| Ok(false)).unwrap();
        assert_eq!(
            (first.text.as_str(), rest.text.as_str()),
            ("👍🏽", "e\u{301}z")
        );

        let (first, rest) = split_word_to_fit_width(&word("👍🏽e\u{301}z"), &mut |w| {
            Ok(w[0].text.graphemes(true).count() <= 2)
        })
        .unwrap();
        assert_eq!(
            (first.text.as_str(), rest.text.as_str()),
            ("👍🏽e\u{301}", "z")
        );
    }

    #[test]
    fn a_wide_word_is_split_into_the_parts_that_fit() {
        let mut fits_three = |text: &str| Ok(text.graphemes(true).count() <= 3);
        assert_eq!(
            split_wide_word("abcdefgh", &mut fits_three).unwrap(),
            (vec!["abc", "def", "gh"], true)
        );
        // A grapheme that does not fit is a part of its own.
        assert_eq!(
            split_wide_word("a\u{301}b", &mut |_| Ok(false)).unwrap(),
            (vec!["a\u{301}", "b"], false)
        );
        assert_eq!(
            split_wide_word("", &mut fits_three).unwrap(),
            (vec![], false)
        );
        // An error of the measurement ends the split.
        assert_eq!(
            split_wide_word("abcd", &mut |text| match text {
                "abc" => Err(TextError::InvalidFont),
                _ => Ok(true),
            }),
            Err(TextError::InvalidFont)
        );
    }

    #[test]
    fn split_line_push_pop_drops_joiners_on_break_and_preserves_order() {
        let line = vec![
            word("alpha"),
            word(" "),
            word("beta"),
            word(" "),
            word("gamma"),
            word(" "),
            word("superlongword"),
        ];
        let wrapped = split_line_to_fit_width(&line, &mut |words| {
            let chars: usize = words.iter().map(|w| w.text.chars().count()).sum();
            Ok(chars <= 10)
        })
        .unwrap();
        let texts: Vec<String> = wrapped
            .iter()
            .map(|l| l.iter().map(|w| w.text.as_str()).collect())
            .collect();
        assert_eq!(texts, vec!["alpha beta", "gamma", "superlongw", "ord"]);
    }

    #[test]
    fn split_line_rejects_embedded_newline() {
        let mut always_fits = |_: &[Word]| Ok(true);
        assert_eq!(
            split_line_to_fit_width(&[word("ok")], &mut always_fits)
                .unwrap()
                .len(),
            1
        );
        let line = vec![word("ok"), word("bad\nword")];
        assert!(matches!(
            split_line_to_fit_width(&line, &mut always_fits),
            Err(TextError::NewlineInLine)
        ));
    }

    #[test]
    fn split_word_does_not_over_allocate_capacity_for_long_words() {
        let long = "a".repeat(4_000);
        let wrapped = split_line_to_fit_width(&[word(&long)], &mut |words| {
            let len: usize = words.iter().map(|w| w.text.len()).sum();
            Ok(len <= 8)
        })
        .unwrap();
        assert_eq!(wrapped.len(), 500);
        let total_cap: usize = wrapped
            .iter()
            .flat_map(|line| line.iter())
            .map(|w| w.text.capacity())
            .sum();
        // Linear in the output length, not quadratic in word length.
        assert!(total_cap <= 16_000, "unexpected total capacity {total_cap}");
    }

    #[test]
    fn shaping_work_grows_linearly_for_oversized_words() {
        fn measure_work(repeats: usize, keep_words: bool) -> (usize, usize) {
            let source = "a".repeat(repeats);
            let line = [word("start"), word(&source), word("end")];
            let mut measured_bytes = 0;
            let mut fits = |words: &[Word]| {
                measured_bytes += words.iter().map(|word| word.text.len()).sum::<usize>();
                Ok(measure_words(words, 16.0, str::to_owned).unwrap() <= 120.0)
            };
            let whole = &mut |words: &[Word]| {
                Ok(measure_words(words, 16.0, str::to_owned).unwrap() <= 480.0)
            };
            let wrapped =
                split_line_keeping_words(&line, &mut fits, keep_words.then_some(whole)).unwrap();
            let text: String = wrapped
                .iter()
                .flatten()
                .map(|word| word.text.as_str())
                .collect();
            assert_eq!(text, format!("start{source}end"));
            (measured_bytes, wrapped.len())
        }

        for keep_words in [false, true] {
            let (bytes, lines) = measure_work(2_000, keep_words);
            let (double_bytes, double_lines) = measure_work(4_000, keep_words);
            assert!(lines > 100 && double_lines > lines);
            assert!(double_bytes <= 2 * bytes + 120, "{bytes} → {double_bytes}");
        }
    }
}
