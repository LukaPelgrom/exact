//! `text-transform: capitalize` words, as the browser's word iterator finds them.

use exact_core::style_ir::apply_text_transform;

/// A word goes on across an apostrophe or a middle dot between two letters,
/// and through `_` (UAX #29 WB6, WB7, WB13a, WB13b), as Chrome capitalises it: "don't"
/// is one word, not "Don'T". A digit before the mark, or no letter after it,
/// still ends the word.
#[test]
fn capitalize_keeps_a_word_across_an_apostrophe_between_letters() {
    for (text, want) in [
        ("hello world", "Hello World"),
        ("don't stop", "Don't Stop"),
        ("it's o'brien's café", "It's O'brien's Café"),
        ("rock\u{2019}n\u{2019}roll", "Rock\u{2019}n\u{2019}roll"),
        (
            "a\u{2018}b a\u{2019}b a\u{2024}b a\u{ff07}b",
            "A\u{2018}b A\u{2019}b A\u{2024}b A\u{ff07}b",
        ),
        ("l\u{b7}l a_b x1y", "L\u{b7}l A_b X1y"),
        ("snake_case word", "Snake_case Word"),
        ("_abc", "_Abc"),
        ("snake\u{ff3f}case CO₂_total", "Snake\u{ff3f}case CO₂_total"),
        ("4:42\u{202f}pm", "4:42\u{202f}pm"),
        ("서울·busan 日·map", "서울·Busan 日·Map"),
        ("կ\u{55a}ուզեմ a\u{5f3}b", "Կ\u{55a}ուզեմ A\u{5f3}b"),
        ("example.com a:b", "Example.Com A:B"),
        ("'quoted' word", "'Quoted' Word"),
        ("1'b", "1'B"),
        ("a'1", "A'1"),
        ("x'", "X'"),
    ] {
        assert_eq!(apply_text_transform(text, 3), want, "{text:?}");
    }
}
