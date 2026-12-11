//! Japanese services' titles (TVer's, Niconico's): telling a show's name
//! however it's written (full-width letters and digits, brackets, spaces),
//! and an episode's number from its title ("第12話", "第十二話", "#12").

use std::sync::LazyLock;

use regex::Regex;

/// Whether a name is written in Japanese (kana or kanji in it).
pub fn is_japanese(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c,
            '\u{3040}'..='\u{30ff}' // hiragana, katakana
            | '\u{3400}'..='\u{4dbf}' // CJK extension A
            | '\u{4e00}'..='\u{9fff}' // CJK
            | '\u{ff66}'..='\u{ff9f}' // half-width katakana
        )
    })
}

/// Full-width letters, digits and signs as their ASCII ones ("ＡＢ１" is
/// "AB1"), the ideographic space a space.
pub fn narrow(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{3000}' => ' ',
            _ => c,
        })
        .collect()
}

/// A name as it's compared: narrowed, lowercased, letters, digits, kana
/// and kanji only (brackets, spaces and signs left out), without what a
/// broadcaster puts before an anime's name ("TVアニメ『…』").
pub fn key(s: &str) -> String {
    let n = narrow(s);
    let mut n = n.trim();
    for prefix in ["TVアニメ", "テレビアニメ", "アニメ"] {
        if let Some(rest) = n.strip_prefix(prefix) {
            // Only when it stands apart from the name ("アニメ「…」",
            // "TVアニメ …"), not when it begins it.
            if rest.starts_with(['「', '『', ' ', '\u{3000}', '：', ':', '・']) {
                n = rest;
                break;
            }
        }
    }
    n.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A number written in kanji ("十二", "二十三", "百"); none if it isn't one.
fn kanji_number(s: &str) -> Option<u32> {
    let digit = |c: char| "〇一二三四五六七八九".chars().position(|d| d == c);
    let mut total = 0u32;
    let mut current: Option<u32> = None;
    for c in s.chars() {
        match c {
            '十' | '百' => {
                let unit = if c == '十' { 10 } else { 100 };
                total += current.unwrap_or(1) * unit;
                current = None;
            }
            _ => current = Some(current.unwrap_or(0) * 10 + digit(c)? as u32),
        }
    }
    let n = total + current.unwrap_or(0);
    (n > 0).then_some(n)
}

/// An episode's number, as its title says it: "第12話", "第１２話",
/// "第十二話", "第12回", "#12", "＃12", "Episode 12", "EP12".
pub fn episode_number(title: &str) -> Option<u32> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)第\s*([0-9]+|[〇一二三四五六七八九十百]+)\s*[話回]|#\s*([0-9]+)|\bep(?:isode)?\.?\s*([0-9]+)",
        )
        .unwrap()
    });
    let title = narrow(title);
    let c = NUMBER.captures(&title)?;
    let n = c.get(1).or(c.get(2)).or(c.get(3))?.as_str();
    n.parse()
        .ok()
        .or_else(|| kanji_number(n))
        .filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_name_however_its_written() {
        assert!(is_japanese("灯のともる街"));
        assert!(is_japanese("ランプストリート"));
        assert!(!is_japanese("Lamp Street"));
        assert_eq!(key("ＬＡＭＰ　Street！"), "lampstreet");
        assert_eq!(key("TVアニメ『灯のともる街』"), "灯のともる街");
        assert_eq!(key("アニメ「夜の潮」"), "夜の潮");
        assert_eq!(key("灯のともる街 第2期"), "灯のともる街第2期");
        // A name that begins with the word keeps it.
        assert_eq!(key("アニメーション街"), "アニメーション街");
    }

    #[test]
    fn reads_an_episodes_number() {
        assert_eq!(episode_number("第12話「夜の潮」"), Some(12));
        assert_eq!(
            episode_number("灯のともる街　第１２話　インクの道"),
            Some(12)
        );
        assert_eq!(episode_number("第十二話"), Some(12));
        assert_eq!(episode_number("第二十三話"), Some(23));
        assert_eq!(episode_number("第一話"), Some(1));
        assert_eq!(episode_number("第3回"), Some(3));
        assert_eq!(episode_number("#7 インクの道"), Some(7));
        assert_eq!(episode_number("＃７"), Some(7));
        assert_eq!(episode_number("Episode 4"), Some(4));
        assert_eq!(episode_number("灯のともる街 特別編"), None);
        assert_eq!(episode_number("第0話"), None);
    }
}
