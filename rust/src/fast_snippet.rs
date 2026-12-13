//! `tantivy::snippet::SnippetGenerator`, without its per-token lowercasing.
//!
//! tantivy looks every token of a result's text up as `token.text.to_lowercase()`: a new
//! `String` per token, built through Unicode's case table, though the analyzer already
//! lowercased the token. On Hebrew results that was ~10% of search CPU. This is the same
//! fragment search and selection (tantivy 0.27, `src/snippet/mod.rs`), with the lookup
//! done in place when the token has no case ([`crate::fast_lowercase`]). The output is the
//! same; `matches_tantivy` checks it against tantivy's generator.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Range;

use htmlescape::encode_minimal;
use tantivy::tokenizer::{TextAnalyzer, Token};
use tantivy::Score;

use crate::fast_lowercase::{is_caseless_lower, str_to_lowercase};

const DEFAULT_SNIPPET_PREFIX: &str = "<b>";
const DEFAULT_SNIPPET_POSTFIX: &str = "</b>";

struct FragmentCandidate {
    score: Score,
    start_offset: usize,
    stop_offset: usize,
    highlighted: Vec<Range<usize>>,
}

impl FragmentCandidate {
    fn new(start_offset: usize) -> FragmentCandidate {
        FragmentCandidate {
            score: 0.0,
            start_offset,
            stop_offset: start_offset,
            highlighted: vec![],
        }
    }

    fn try_add_token(&mut self, token: &Token, terms: &BTreeMap<String, Score>) {
        self.stop_offset = token.offset_to;
        let score = if is_caseless_lower(&token.text) {
            terms.get(token.text.as_str())
        } else {
            terms.get(&str_to_lowercase(&token.text))
        };
        if let Some(&score) = score {
            self.score += score;
            self.highlighted.push(token.offset_from..token.offset_to);
        }
    }
}

/// The same as `tantivy::snippet::Snippet`.
#[derive(Debug)]
pub(crate) struct Snippet {
    fragment: String,
    fragment_range: Range<usize>,
    highlighted: Vec<Range<usize>>,
    snippet_prefix: String,
    snippet_postfix: String,
}

impl Snippet {
    fn new(fragment: &str, fragment_range: Range<usize>, highlighted: Vec<Range<usize>>) -> Self {
        Self {
            fragment: fragment.to_string(),
            fragment_range,
            highlighted,
            snippet_prefix: DEFAULT_SNIPPET_PREFIX.to_string(),
            snippet_postfix: DEFAULT_SNIPPET_POSTFIX.to_string(),
        }
    }

    fn empty() -> Snippet {
        Snippet {
            fragment: String::new(),
            fragment_range: 0..0,
            highlighted: Vec::new(),
            snippet_prefix: String::new(),
            snippet_postfix: String::new(),
        }
    }

    pub(crate) fn to_html(&self) -> String {
        let mut html = String::new();
        let mut start_from: usize = 0;
        for item in collapse_overlapped_ranges(&self.highlighted) {
            html.push_str(&encode_minimal(&self.fragment[start_from..item.start]));
            html.push_str(&self.snippet_prefix);
            html.push_str(&encode_minimal(&self.fragment[item.clone()]));
            html.push_str(&self.snippet_postfix);
            start_from = item.end;
        }
        html.push_str(&encode_minimal(
            &self.fragment[start_from..self.fragment.len()],
        ));
        html
    }

    pub(crate) fn fragment(&self) -> &str {
        &self.fragment
    }

    pub(crate) fn fragment_range(&self) -> Range<usize> {
        self.fragment_range.clone()
    }

    pub(crate) fn highlighted(&self) -> &[Range<usize>] {
        &self.highlighted
    }

    pub(crate) fn set_snippet_prefix_postfix(&mut self, prefix: &str, postfix: &str) {
        self.snippet_prefix = prefix.to_string();
        self.snippet_postfix = postfix.to_string()
    }
}

/// The same as `tantivy::snippet::SnippetGenerator` built with `SnippetGenerator::new`.
pub(crate) struct FastSnippetGenerator {
    terms_text: BTreeMap<String, Score>,
    tokenizer: TextAnalyzer,
    max_num_chars: usize,
}

impl FastSnippetGenerator {
    pub(crate) fn new(
        terms_text: BTreeMap<String, Score>,
        tokenizer: TextAnalyzer,
        max_num_chars: usize,
    ) -> Self {
        Self {
            terms_text,
            tokenizer,
            max_num_chars,
        }
    }

    pub(crate) fn snippet(&self, text: &str) -> Snippet {
        let fragment_candidates = search_fragments(
            &mut self.tokenizer.clone(),
            text,
            &self.terms_text,
            self.max_num_chars,
        );
        select_best_fragment_combination(&fragment_candidates[..], text)
    }
}

fn search_fragments(
    tokenizer: &mut TextAnalyzer,
    text: &str,
    terms: &BTreeMap<String, Score>,
    max_num_chars: usize,
) -> Vec<FragmentCandidate> {
    use tantivy::tokenizer::TokenStream;
    let mut token_stream = tokenizer.token_stream(text);
    let mut fragment = FragmentCandidate::new(0);
    let mut fragments: Vec<FragmentCandidate> = vec![];
    while let Some(next) = token_stream.next() {
        if (next.offset_to - fragment.start_offset) > max_num_chars {
            if fragment.score > 0.0 {
                fragments.push(fragment)
            };
            fragment = FragmentCandidate::new(next.offset_from);
        }
        fragment.try_add_token(next, terms);
    }
    if fragment.score > 0.0 {
        fragments.push(fragment)
    }
    fragments
}

fn select_best_fragment_combination(fragments: &[FragmentCandidate], text: &str) -> Snippet {
    let best_fragment_opt = fragments.iter().max_by(|left, right| {
        let cmp_score = left
            .score
            .partial_cmp(&right.score)
            .unwrap_or(Ordering::Equal);
        if cmp_score == Ordering::Equal {
            (right.start_offset, right.stop_offset).cmp(&(left.start_offset, left.stop_offset))
        } else {
            cmp_score
        }
    });
    if let Some(fragment) = best_fragment_opt {
        let fragment_text = &text[fragment.start_offset..fragment.stop_offset];
        let highlighted = fragment
            .highlighted
            .iter()
            .map(|item| item.start - fragment.start_offset..item.end - fragment.start_offset)
            .collect();
        Snippet::new(
            fragment_text,
            fragment.start_offset..fragment.stop_offset,
            highlighted,
        )
    } else {
        Snippet::empty()
    }
}

fn collapse_overlapped_ranges(ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|range| (range.start, range.end));
    sorted.dedup();
    let mut result = Vec::<Range<usize>>::new();
    for range in &sorted {
        if let Some(last) = result.last_mut() {
            if last.end > range.start {
                last.end = std::cmp::max(last.end, range.end);
            } else {
                result.push(range.clone());
            }
        } else {
            result.push(range.clone());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hebrew_tokenizer::HebrewTokenizer;
    use tantivy::schema::{Schema, TEXT};
    use tantivy::snippet::SnippetGenerator;
    use tantivy::tokenizer::{LowerCaser, WhitespaceTokenizer};

    fn analyzers() -> Vec<TextAnalyzer> {
        vec![
            TextAnalyzer::builder(HebrewTokenizer {
                emit_quote_free: true,
                keep_marks: false,
            })
            .filter(crate::fast_lowercase::FastLowerCaser)
            .build(),
            TextAnalyzer::builder(HebrewTokenizer {
                emit_quote_free: true,
                keep_marks: true,
            })
            .filter(LowerCaser)
            .build(),
            // Tokens that keep capitals: the lowercase lookup is what finds them.
            TextAnalyzer::builder(WhitespaceTokenizer::default()).build(),
        ]
    }

    #[test]
    fn matches_tantivy() {
        let field = Schema::builder().add_text_field("t", TEXT);
        let texts = [
            "",
            "שבת שלום ומבורך, שבת קודש. אמר רבי יוחנן: שבת",
            "רמב\"ם ורמבם ז\"ל תוס' שבת שבתות SHABBAT Shabbat shabbat",
            "בְּרֵאשִׁית בָּרָא אֱלֹהִים אֵת הַשָּׁמַיִם וְאֵת הָאָרֶץ <b>שבת</b> & < >",
            "ΟΔΟΣ οδος Σ σ ς İstanbul istanbul ǅ ǆ",
            "שבת אחת שבת שתיים שבת שלוש שבת ארבע שבת חמש שבת שש שבת שבע שבת שמונה שבת \
             תשע שבת עשר שבת אחת עשרה שבת שתים עשרה ושבת ושבת שבת ושבת ושבת",
        ];
        let mut terms = BTreeMap::new();
        for (term, score) in [
            ("שבת", 0.5),
            ("רמב\"ם", 0.25),
            ("רמבם", 0.25),
            ("shabbat", 0.1),
            ("οδος", 0.3),
            ("σ", 0.2),
            ("istanbul", 0.2),
            ("ǆ", 0.2),
            ("ושבת", 0.05),
            ("<b>שבת</b>", 0.4),
        ] {
            terms.insert(term.to_string(), score);
        }
        for analyzer in analyzers() {
            for max in [0, 5, 20, 40, 150, 1000] {
                let theirs = SnippetGenerator::new(terms.clone(), analyzer.clone(), field, max);
                let ours = FastSnippetGenerator::new(terms.clone(), analyzer.clone(), max);
                for text in texts {
                    let (mut a, mut b) = (theirs.snippet(text), ours.snippet(text));
                    assert_eq!(a.fragment(), b.fragment(), "{text:?} {max}");
                    assert_eq!(a.fragment_range(), b.fragment_range(), "{text:?} {max}");
                    assert_eq!(a.highlighted(), b.highlighted(), "{text:?} {max}");
                    assert_eq!(a.to_html(), b.to_html(), "{text:?} {max}");
                    a.set_snippet_prefix_postfix("[[", "]]");
                    b.set_snippet_prefix_postfix("[[", "]]");
                    assert_eq!(a.to_html(), b.to_html(), "{text:?} {max}");
                }
            }
        }
    }
}
