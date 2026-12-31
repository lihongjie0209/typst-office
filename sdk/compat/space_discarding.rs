// From typst/codex 2e43ab9, Apache-2.0. Test module omitted.
//! Whether to keep or discard space characters that are inferred due to
//! newlines in markup.
//!
//! These definitions allow Chinese and Japanese text to be broken across lines
//! in Typst markup without producing spaces.
//!
//! This is included in Codex for use by other markup systems such as static
//! site generators, Markdown implementations, or HTML renderers.
//!
//! ## Rationale
//!
//! Typst markup should be an ergonomic system to use regardless of which script
//! you are writing in. If there are behaviors Typst applies by default which
//! are obviously wrong in common cases, we endeavor to fix those defaults
//! instead of requiring every user to manually specify an alternative.
//!
//! A common obviously wrong behavior is adding space characters between Chinese
//! and Japanese text split across lines. Chinese and Japanese don't use spaces
//! in writing, but it's still reasonable for authors to format their text files
//! with maximum widths and split text across lines. Applying the rule for Latin
//! text to infer a space from newlines for Chinese and Japanese is incorrect.
//!
//! The straightforward alternative would be to determine whether to keep or
//! discard spaces based solely on a user-provided language tag. But we do not
//! expect authors to tag every individual use of other languages inserted into
//! a main text, which is common in Chinese and Japanese. We may use language
//! tags to improve the current definitions in the future, but we do not
//! consider tags to be a valid replacement for correct default behavior.
//!
//! ## Note on "Writing Systems"
//!
//! Comments in this file use "writing system" as a colloquial term to describe
//! individual scripts or commonly understood collections of scripts. This is
//! because writing out the "Han, Bopomofo, Hiragana, Katakana, and Yi" scripts
//! and distinguishing correctly between Traditional Chinese, Simplified
//! Chinese, and Kanji is a lot of effort. And while this discussion mainly
//! cites Chinese and Japanese for clarity, we endeavor to have ergonomic
//! behavior for all writing systems, scripts, and languages.
//!
//! Much of the research on writing systems used for this feature was based on
//! the wonderfully detailed [Orthography Descriptions][scriptnotes] by Richard
//! Ishida. They proved invaluable here, and are certainly helping his mission
//! of making the World Wide Web worldwide :)
//!
//! [scriptnotes]: https://r12a.github.io/scripts/index.html#scriptnotes

use icu_properties::props::{EastAsianWidth, Emoji, Script};
use icu_properties::{CodePointMapDataBorrowed, CodePointSetDataBorrowed};

/// Whether to discard an inferred space between two strings. This is `true`
/// when the inner character of _either_ string is unambiguously from a writing
/// system which does not use space characters. Otherwise the inferred space
/// should be kept.
///
/// Currently this check includes characters which we determine to be from the
/// Chinese, Japanese, or Yi writing systems plus ideographic punctuation. Note
/// that Korean does use spaces between words and predominantly uses Latin
/// punctuation instead of ideographic punctuation.
///
/// We currently do not discard inferred space characters from writing systems
/// which use spaces only between phrases or sentences. This is because there
/// are no clear distinctions for where phrases or sentences may or may not
/// start/end, so we fall back to keeping all spaces instead of trying to make
/// smart inferences that authors may not expect.
///
/// We may extend this definition in the future by adding an argument for a
/// language tag to improve the behavior around ambiguous characters. We may
/// also analyze grapheme clusters instead of single characters, but we would
/// only check one grapheme cluster from each string.
#[inline]
pub fn discard_space_between(before: &str, after: &str) -> bool {
    // Get the inner characters first since we often need to check both.
    let before_c = before.chars().next_back();
    let after_c = after.chars().next();
    // Discard spaces if either character's writing system does not use spaces.
    // Keep spaces if both character's writing system uses spaces.
    before_c.is_some_and(|c| writing_system_spacing(c) == WritingSystemSpacing::No)
        || after_c.is_some_and(|c| writing_system_spacing(c) == WritingSystemSpacing::No)
}

/// Whether a character is part of a writing system that uses space characters.
///
/// The only common writing systems which do not use space characters in any
/// respect are Chinese, Japanese, and Yi.
///
/// These systems do use empty space in writing, but it is empty due to the lack
/// of ink in ideographic characters typeset on a grid (like the ideographic
/// fullstop `。`), not due to explicit space characters in text.
///
/// Some ideographic punctuation characters primarily used by Chinese, Japanese,
/// and Yi are also used in Korean writing (which uses spaces between words).
/// But these are often used in vertical writing whereas modern Korean
/// predominantly uses Latin punctuation when written horizontally. So this
/// definition treats these shared characters as part of the writing systems
/// which do not use space characters.
///
/// The term "ideographic punctuation" is meant colloquially, and is not related
/// to the "Ideographic Symbols and Punctuation" Unicode block. This is
/// discussed more in `test_ideographic_punctuation_spacing` below.
///
/// ## How Writing Systems use Space Characters
///
/// Beside Chinese, Japanese, and Yi, most writing systems in active use today
/// do use space characters to separate text. Some writing systems use spaces to
/// separate words, some to separate syllables, and some to separate only
/// phrases or sentences.
///
/// Using spaces between **words** is the most common and includes writing
/// systems such as Latin, Arabic, Cyrillic, Korean, and Hebrew. It also
/// includes many Brahmic (or Indic) scripts such as Devanagari, Bengali,
/// Telugu, Tamil, Gujarati, and Kannada.
///
/// However, many active writing systems use spaces not between words, but
/// between **phrases and sentences**, sometimes with other punctuation,
/// sometimes without. This includes Thai, Javanese, Burmese, Khmer, Tibetan,
/// and Lao. The Balinese script is likely in this category, but it is hard to
/// find good examples of its use online.
///
/// Of course, space character frequency for writing systems differs greatly
/// both between systems and within systems when used for different languages.
///
/// Kinds of space usage do not fall along the common distinction of alphabets,
/// abjads, abugidas, or syllabaries that are normally used to distinguish
/// writing systems. Examples of both word spacing and phrase/sentence spacing
/// are present in both alphabets (Latin/Lao) and abugidas (Devanagari/Thai),
/// although abugidas dominate in phrase/sentence spacing.
///
/// Finally, one writing system uses spaces uniquely and deserves its own
/// section:
///
/// ### Ethiopic script (Ge'ez Script)
/// - <https://r12a.github.io/scripts/ethi/am.html#word>
/// - <https://en.wikipedia.org/wiki/Ge%CA%BDez_script>
///
/// The Ethiopic script, or Ge'ez script, is primarily used in the Amharic,
/// Tigrinya, and Tigre languages, and has historically used `፡` U+1361 ETHIOPIC
/// WORDSPACE as a separator between words instead of space characters, but
/// modern text is increasingly using normal spaces instead of the wordspace
/// character. Ethiopic also has several native punctuation characters like `፣`
/// U+1363 ETHIOPIC COMMA and `።` U+1362 ETHIOPIC FULL STOP. A notable
/// complication is that writers very often insert the full stop by writing two
/// wordspace characters instead of using the dedicated codepoint.
///
/// The wordspace character generally attaches to the end of words when spacing
/// is added (such as for justification), and linebreaks should never separate
/// the wordspace from its preceding character. When using the wordspace
/// character, justified text can insert whitespace either on both sides of the
/// wordspace, centering it between words, or immediately after the wordspace,
/// leaving it connected to the previous word.
///
/// We should avoid introducing space characters that the author didn't intend
/// after the wordspace character, but the situation is tricky. A simple rule
/// could be to discard an inferred space which comes after the wordspace
/// character (under the assumption that the wordspace is being used as a
/// space). But this is insufficient as the writer may be using normal spaces
/// instead of wordspaces generally, but still be using pairs of wordspace
/// characters in place of the Ethiopic full stop, after which they would likely
/// expect an inferred space from a newline.
///
/// Given this complexity, we shouldn't try to automatically discard spaces
/// around Ethiopic script characters, so we currently treat it like a writing
/// system which does use spaces.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
enum WritingSystemSpacing {
    /// Characters whose writing systems do not use space characters to separate
    /// text.
    ///
    /// Only Chinese, Japanese, and Yi do not use spaces. This also includes
    /// common ideographic punctuation characters.
    ///
    /// Amusingly, this also includes U+3000 `　` IDEOGRAPHIC SPACE.
    No,
    /// Characters whose writing system does use space characters, or characters
    /// whose writing system is ambiguous between writing systems which do or
    /// don't use spaces (such as the curly quotes U+201C “ and U+201D ” which
    /// are used in Latin and in Chinese/Japanese).
    ///
    /// That includes writing systems which use spaces in any way, such as
    /// between syllables, words, phrases, or sentences.
    YesOrAmbiguous,
}

/// Determine the [`WritingSystemSpacing`] for a character.
///
/// It was very useful to consult the `UnicodeSet` utility when defining this
/// function: <https://util.unicode.org/UnicodeJsps/list-unicodeset.jsp>.
#[inline]
fn writing_system_spacing(c: char) -> WritingSystemSpacing {
    const SCRIPT_MAP: CodePointMapDataBorrowed<Script> = CodePointMapDataBorrowed::new();
    const EAW_MAP: CodePointMapDataBorrowed<EastAsianWidth> =
        CodePointMapDataBorrowed::new();
    const EMOJI_SET: CodePointSetDataBorrowed = CodePointSetDataBorrowed::new::<Emoji>();

    // Just checking the `Script` property gets us most of the way to
    // determining the character's writing system spacing.
    match SCRIPT_MAP.get(c) {
        Script::Han
        | Script::Bopomofo
        | Script::Hiragana
        | Script::Katakana
        | Script::Yi => WritingSystemSpacing::No,

        // Chinese combining ideographic tone marks (U+302A-U+302D) and Japanese
        // voicing marks (U+3099-U+309A).
        Script::Inherited
            if matches!(
                c,
                '\u{302A}'..='\u{302D}' | '\u{3099}'..='\u{309A}',
            ) =>
        {
            WritingSystemSpacing::No
        }

        // We check for an East Asian Width of `Fullwidth`, `Halfwidth`, or
        // `Wide` to determine the `Script=Common` characters that are likely to
        // be used in East Asian typography. Unfortunately even among those
        // there are several exceptions we want to consider as `YesOrAmbiguous`,
        // notably that most emoji characters are `Wide`. More edge cases are
        // discussed in detail in `test_ideographic_punctuation_spacing` and
        // `test_emoji_presentation_spacing` below.
        //
        // This applies `No` to roughly 700 characters (mainly symbols and
        // punctuation).
        Script::Common => match EAW_MAP.get(c) {
            EastAsianWidth::Fullwidth => WritingSystemSpacing::No,

            // We exclude `₩` as it is specifically Korean and to match the
            // behavior of `¥`.
            // <https://www.unicode.org/reports/tr11/tr11-44.html#ED3>
            EastAsianWidth::Halfwidth if c != '₩' => WritingSystemSpacing::No,

            // Emoji are used in many writing systems (no emoji are `Fullwidth`
            // or `Halfwidth`).
            EastAsianWidth::Wide if !EMOJI_SET.contains(c) => WritingSystemSpacing::No,

            // The circled numbers on black squares likely shouldn't have been
            // given `EA=Ambiguous`.
            // <https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-22/#G37527>
            EastAsianWidth::Ambiguous if matches!(c, '㉈'..='㉏') => {
                WritingSystemSpacing::No
            }

            _ => WritingSystemSpacing::YesOrAmbiguous,
        },

        // Everything else is from a writing system using space characters or is
        // ambiguous in its writing system.
        _ => WritingSystemSpacing::YesOrAmbiguous,
    }
}
