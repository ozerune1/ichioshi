//! What the Japanese publishers' sites share: a manga's names as they're
//! asked and compared there (its Japanese ones first; widths and marks
//! aside), and an episode's number as they write it ("第12話", "#12",
//! "第十二話").

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

/// Whether a name's Japanese (has kana or kanji).
pub fn is_japanese(s: &str) -> bool {
    crate::manga::kakuyomu::japanese(s)
}

/// Full-width letters, digits and marks ("ＡＢＣ１２", "＃") made plain
/// ASCII; an ideographic space, a space.
pub fn narrowed(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{3000}' => ' ',
            c => c,
        })
        .collect()
}

/// A name to compare: its letters and digits only (no spaces or marks:
/// "〜", "！", "・"), lowercase, whatever their width.
pub fn squeezed(s: &str) -> String {
    narrowed(s)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// What a Japanese site is asked by: the manga's Japanese names (two at
/// most), then one in Latin letters (its English, or romaji).
pub fn queries(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut add = |n: &String, out: &mut Vec<String>| {
        let q = narrowed(n).split_whitespace().collect::<Vec<_>>().join(" ");
        let s = squeezed(&q);
        if s.is_empty() || seen.contains(&s) {
            return false;
        }
        seen.push(s);
        out.push(q);
        true
    };
    let mut japanese = 0;
    for n in names.iter().filter(|n| is_japanese(n)) {
        if japanese < 2 && add(n, &mut out) {
            japanese += 1;
        }
    }
    for n in names.iter().filter(|n| !is_japanese(n)) {
        if add(n, &mut out) {
            break;
        }
    }
    out
}

/// Whether a site's title is one of the manga's names.
pub fn named(title: &str, names: &[String]) -> bool {
    let t = squeezed(title);
    !t.is_empty() && names.iter().any(|n| squeezed(n) == t)
}

/// A number in kanji ("十二", "百五", "二〇").
fn kanji_number(s: &str) -> Option<u32> {
    let digit = |c: char| "〇一二三四五六七八九".chars().position(|d| d == c);
    if !s.contains(['十', '百', '千']) {
        // Digit by digit ("二〇" is 20).
        return s
            .chars()
            .try_fold(0u32, |n, c| Some(n * 10 + digit(c)? as u32));
    }
    let (mut total, mut pending) = (0u32, None::<u32>);
    for c in s.chars() {
        let unit = match c {
            '十' => 10,
            '百' => 100,
            '千' => 1000,
            c => {
                pending = Some(digit(c)? as u32);
                continue;
            }
        };
        total += pending.take().unwrap_or(1) * unit;
    }
    Some(total + pending.unwrap_or(0))
}

/// An episode's number in its title as these sites write it: "第12話",
/// "第十二話", "12話", "#12", "Episode 12", "その12", "[12]"; none for
/// one that has none (a one-shot, an extra).
pub fn number(title: &str) -> Option<f64> {
    const N: &str = r"([0-9]+(?:\.[0-9]+)?)";
    const UNIT: &str = r"(?:話|回|章|夜|幕|羽|限|発|号|節|局|景|食|曲|戦|撃|巻)";
    static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            format!(r"第\s*{N}\s*{UNIT}"),
            format!(r"{N}\s*{UNIT}"),
            format!(r"#\s*{N}"),
            format!(r"(?i)\b(?:episode|ep\.?|chapter|ch\.?|act|stage|lesson|step|phase)\s*{N}"),
            format!(r"(?:その|其の)\s*{N}"),
            format!(r"^\s*[\[【(（]?\s*{N}\s*[\]】)）]"),
            format!(r"^\s*{N}\s*$"),
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    static KANJI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"第\s*([〇一二三四五六七八九十百千]+)\s*{UNIT}")).unwrap()
    });
    let t = narrowed(title);
    if let Some(n) = PATTERNS
        .iter()
        .find_map(|p| p.captures(&t)?[1].parse::<f64>().ok())
    {
        return Some(n);
    }
    KANJI
        .captures(&t)
        .and_then(|c| kanji_number(&c[1]))
        .map(f64::from)
}

/// What's left of an episode's title once its number's taken out (and
/// the brackets it was in), if anything is, and it isn't only the
/// series' name again.
pub fn subtitle(title: &str, series: &[String]) -> Option<String> {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"[\[【(（]?\s*(?:第\s*[0-9〇一二三四五六七八九十百千.]+\s*\S|[0-9.]+\s*話|#\s*[0-9.]+)\s*[\]】)）]?",
        )
        .unwrap()
    });
    let t = narrowed(title);
    let rest = MARKER.replace(&t, " ");
    let rest = rest
        .trim_matches(|c: char| c.is_whitespace() || "-:：・|｜/".contains(c))
        .to_owned();
    (!rest.is_empty() && !named(&rest, series)).then_some(rest)
}

/// A number as chapters are numbered ("12", "12.5").
pub fn shown(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        let s = format!("{n:.2}");
        s.trim_end_matches('0').to_owned()
    }
}

/// Episodes' numbers in reading order, one sharing another's (a part of
/// it: "前編", "後編", "①") given the next tenth (12, 12.1, 12.2), so
/// each is listed.
pub fn apart(numbers: &[f64]) -> Vec<f64> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    numbers
        .iter()
        .map(|&n| {
            let count = seen.entry(shown(n)).or_insert(0);
            let at = n + f64::from(*count) / 10.0;
            *count += 1;
            (at * 100.0).round() / 100.0
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_episode_numbers() {
        assert_eq!(number("[第1話]灯の街"), Some(1.0));
        assert_eq!(number("第１２話　夜の潮"), Some(12.0), "full-width digits");
        assert_eq!(number("第十二話"), Some(12.0));
        assert_eq!(number("第二十三回"), Some(23.0));
        assert_eq!(number("第百五話"), Some(105.0));
        assert_eq!(number("第二〇話"), Some(20.0));
        assert_eq!(number("12話"), Some(12.0));
        assert_eq!(number("＃7 インクの道"), Some(7.0));
        assert_eq!(number("第12.5話"), Some(12.5));
        assert_eq!(number("Episode 4"), Some(4.0));
        assert_eq!(number("その3"), Some(3.0));
        assert_eq!(number("【8】"), Some(8.0));
        assert_eq!(number("読切"), None);
        assert_eq!(number("番外編"), None);
    }

    #[test]
    fn names_and_subtitles() {
        let names = vec!["灯の街".to_owned(), "Lamp Street".to_owned()];
        assert!(named("灯の街", &names));
        assert!(named("灯の街！", &names), "marks aside");
        assert!(named("ＬＡＭＰ　ＳＴＲＥＥＴ", &names), "widths aside");
        assert!(!named("灯の街２", &names));
        assert_eq!(subtitle("[第1話]灯の街", &names), None);
        assert_eq!(subtitle("[第2話]夜の潮", &names), Some("夜の潮".to_owned()));
        assert_eq!(subtitle("第3話", &names), None);
        assert_eq!(
            queries(&[
                "Lamp Street".into(),
                "Tomoshibi no Machi".into(),
                "灯の街".into(),
                "灯の街".into(),
                "灯　の街 外伝".into(),
                "灯の街 第二部".into(),
            ]),
            ["灯の街", "灯 の街 外伝", "Lamp Street"],
            "Japanese first (two), then one in Latin letters"
        );
    }

    #[test]
    fn parts_numbered_apart() {
        assert_eq!(
            apart(&[11.0, 12.0, 12.0, 12.0, 13.0]),
            [11.0, 12.0, 12.1, 12.2, 13.0]
        );
        assert_eq!(shown(12.1), "12.1");
        assert_eq!(shown(12.0), "12");
    }
}
