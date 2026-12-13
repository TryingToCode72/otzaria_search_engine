//! Lowercasing that skips Unicode's case tables for text that has no case.
//!
//! `char::to_lowercase` looks every non-ASCII char up in a table, even a Hebrew letter,
//! which has no case: on a Hebrew corpus that lookup was the largest single cost of
//! indexing (~12% of CPU) and of building result snippets (~25%). Hebrew, its marks and
//! punctuation, and the general punctuation block map to themselves, so for them the
//! lookup is skipped. Every output is exactly what the std/tantivy lowercasing produces;
//! the tests check each skipped char against `char::to_lowercase`.

use tantivy::tokenizer::{Token, TokenFilter, TokenStream, Tokenizer};

/// A char `char::to_lowercase` maps to itself and that is not ASCII.
#[inline(always)]
fn caseless_non_ascii(c: char) -> bool {
    matches!(c,
        '\u{0590}'..='\u{05FF}' // Hebrew: letters, nikud, te'amim, maqaf, geresh...
        | '\u{FB1D}'..='\u{FB4F}' // Hebrew presentation forms
        | '\u{2000}'..='\u{206F}' // general punctuation, invisibles, bidi controls
        | '\u{00A0}'..='\u{00BF}' // Latin-1 punctuation and symbols
    )
}

/// Whether lowercasing `text` (per char or as a `str`) returns it unchanged without any
/// table lookup: ASCII with no capitals, and caseless non-ASCII chars.
#[inline]
pub(crate) fn is_caseless_lower(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_ascii() {
        return !bytes.iter().any(u8::is_ascii_uppercase);
    }
    text.chars().all(|c| {
        if c.is_ascii() {
            !c.is_ascii_uppercase()
        } else {
            caseless_non_ascii(c)
        }
    })
}

/// Pushes `c.to_lowercase()`, skipping the table for chars without case.
#[inline(always)]
fn push_lower(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
    } else if caseless_non_ascii(c) {
        out.push(c);
    } else {
        out.extend(c.to_lowercase());
    }
}

/// The same as `str::to_lowercase`, faster on text without case.
pub(crate) fn str_to_lowercase(text: &str) -> String {
    if is_caseless_lower(text) {
        return text.to_owned();
    }
    // `str::to_lowercase` treats a final sigma specially; leave anything Greek to it.
    if text.chars().any(|c| matches!(c, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}')) {
        return text.to_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        push_lower(c, &mut out);
    }
    out
}

/// Token filter with exactly the output of `tantivy::tokenizer::LowerCaser` (which
/// lowercases per char, with no final-sigma rule).
#[derive(Clone)]
pub(crate) struct FastLowerCaser;

impl TokenFilter for FastLowerCaser {
    type Tokenizer<T: Tokenizer> = FastLowerCaserFilter<T>;

    fn transform<T: Tokenizer>(self, tokenizer: T) -> Self::Tokenizer<T> {
        FastLowerCaserFilter {
            tokenizer,
            buffer: String::new(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct FastLowerCaserFilter<T> {
    tokenizer: T,
    buffer: String,
}

impl<T: Tokenizer> Tokenizer for FastLowerCaserFilter<T> {
    type TokenStream<'a> = FastLowerCaserTokenStream<'a, T::TokenStream<'a>>;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        self.buffer.clear();
        FastLowerCaserTokenStream {
            tail: self.tokenizer.token_stream(text),
            buffer: &mut self.buffer,
        }
    }
}

pub(crate) struct FastLowerCaserTokenStream<'a, T> {
    buffer: &'a mut String,
    tail: T,
}

impl<T: TokenStream> TokenStream for FastLowerCaserTokenStream<'_, T> {
    fn advance(&mut self) -> bool {
        if !self.tail.advance() {
            return false;
        }
        let text = &mut self.tail.token_mut().text;
        if text.is_ascii() {
            text.make_ascii_lowercase();
        } else if !is_caseless_lower(text) {
            self.buffer.clear();
            self.buffer.reserve(text.len());
            for c in text.chars() {
                push_lower(c, self.buffer);
            }
            std::mem::swap(text, self.buffer);
        }
        true
    }

    fn token(&self) -> &Token {
        self.tail.token()
    }

    fn token_mut(&mut self) -> &mut Token {
        self.tail.token_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tantivy::tokenizer::{LowerCaser, TextAnalyzer, WhitespaceTokenizer};

    #[test]
    fn skipped_chars_have_no_lowercase_mapping() {
        for c in (0u32..=0x10FFFF).filter_map(char::from_u32) {
            if !c.is_ascii() && caseless_non_ascii(c) {
                assert_eq!(c.to_lowercase().collect::<String>(), c.to_string(), "{c:?}");
            }
        }
    }

    #[test]
    fn every_char_lowercases_like_std() {
        let mut out = String::new();
        for c in (0u32..=0x10FFFF).filter_map(char::from_u32) {
            out.clear();
            push_lower(c, &mut out);
            assert_eq!(out, c.to_lowercase().collect::<String>(), "{c:?}");
        }
    }

    #[test]
    fn strings_lowercase_like_std() {
        for text in [
            "",
            "abc",
            "ABC def",
            "שָׁלוֹם עולם",
            "רמב\"ם ABC",
            "ΟΔΟΣ ΣΑΣ",
            "Σ",
            "İstanbul",
            "ẞ straße",
            "תּוֹרָה\u{200F}־אוֹר",
            "ﬠﬡ",
            "Ǆ ǅ",
        ] {
            assert_eq!(str_to_lowercase(text), text.to_lowercase(), "{text:?}");
        }
    }

    fn tokens(mut analyzer: TextAnalyzer, text: &str) -> Vec<Token> {
        let mut stream = analyzer.token_stream(text);
        let mut out = Vec::new();
        while stream.advance() {
            out.push(stream.token().clone());
        }
        out
    }

    #[test]
    fn filter_matches_tantivy_lower_caser() {
        let mut text = String::from("שָׁלוֹם ABC Def ΟΔΟΣ İ ẞ ﬠ ǅ x\u{0345}y ");
        for c in (0x80u32..0x3000).filter_map(char::from_u32) {
            if !c.is_whitespace() {
                text.push(c);
                if c as u32 % 7 == 0 {
                    text.push(' ');
                }
            }
        }
        let theirs = TextAnalyzer::builder(WhitespaceTokenizer::default())
            .filter(LowerCaser)
            .build();
        let ours = TextAnalyzer::builder(WhitespaceTokenizer::default())
            .filter(FastLowerCaser)
            .build();
        let (a, b) = (tokens(theirs, &text), tokens(ours, &text));
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(
                (&a.text, a.offset_from, a.offset_to, a.position),
                (&b.text, b.offset_from, b.offset_to, b.position)
            );
        }
    }
}
