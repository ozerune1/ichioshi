//! Small dialogue made bigger. Some subtitles' dialogue is drawn small next
//! to the picture (Crunchyroll's newer ones: about 5% of its height, where
//! fansubs and Crunchyroll's earlier ones are about 7%), and other players
//! put their own style on it, bigger. Ichioshi keeps the file's own style
//! (its font, colours, placement) and only makes it bigger: the dialogue's
//! styles (the main one, "Default", and those of the same font and size:
//! its italics, its flashbacks…) up to 7% of the picture's height, their
//! outline and shadow with them. Signs and other styles stay as they are.
//!
//! The desktop player draws the header so changed (`with_bigger_dialogue`);
//! the phone's player (mpv) is told by style overrides (`mpv_overrides`).
//!
//! Subtitles that are only text (SRT, WebVTT) have no size of their own.
//! They're drawn as big as Aniyomi draws them, 55 on a picture 720 high
//! (7.6%), by all three that give them a style: `subs.rs`, `hls/vtt.rs`
//! and the phone's player (PlayerActivity.kt).

use std::collections::HashMap;

/// Dialogue smaller than this, next to the picture's height, is made
/// bigger; smaller still than the second, it's left alone (dialogue that
/// small is made bigger by its lines themselves, not its style).
const SMALL: f64 = 0.06;
const TINY: f64 = 0.035;
/// How big it's made.
const DIALOGUE: f64 = 0.07;

/// A dialogue style made bigger: its new size, outline and shadow (in the
/// subtitles' own units, as their header has them).
#[derive(Clone, Debug, PartialEq)]
pub struct Bigger {
    pub style: String,
    pub fontsize: f64,
    pub outline: Option<f64>,
    pub shadow: Option<f64>,
}

/// An ASS header read: the height its sizes are measured against (as
/// libass works it out), and its styles' fields with the line each is on.
struct Header {
    height: f64,
    format: Vec<String>,
    styles: Vec<(usize, Vec<String>)>,
}

impl Header {
    fn read(text: &str) -> Header {
        let (mut res_x, mut res_y) = (None::<f64>, None::<f64>);
        let mut section = String::new();
        let mut format: Vec<String> = Vec::new();
        let mut styles = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.starts_with('[') {
                section = line.to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            if section == "[script info]" {
                match key.as_str() {
                    "playresx" => res_x = value.parse().ok().filter(|v| *v > 0.0),
                    "playresy" => res_y = value.parse().ok().filter(|v| *v > 0.0),
                    _ => {}
                }
            } else if section.contains("styles") {
                if key == "format" {
                    format = (value.split(','))
                        .map(|f| f.trim().to_ascii_lowercase())
                        .collect();
                } else if key == "style" && !format.is_empty() {
                    let fields = (value.splitn(format.len(), ','))
                        .map(|f| f.trim().to_owned())
                        .collect();
                    styles.push((n, fields));
                }
            }
        }
        // (libass's: one missing from the other, 4:3; neither, 384×288.)
        let height = match (res_x, res_y) {
            (_, Some(y)) => y,
            (Some(1280.0), None) => 1024.0,
            (Some(x), None) => x * 3.0 / 4.0,
            (None, None) => 288.0,
        };
        Header {
            height,
            format,
            styles,
        }
    }

    fn field(&self, name: &str) -> Option<usize> {
        self.format.iter().position(|f| f == name)
    }

    /// Its styles' names, as libass matches them (case aside).
    fn names(&self) -> Vec<String> {
        let Some(name) = self.field("name") else {
            return Vec::new();
        };
        (self.styles.iter())
            .filter_map(|(_, s)| Some(s.get(name)?.to_lowercase()))
            .collect()
    }

    /// Its dialogue styles made bigger, when its dialogue is small.
    fn bigger(&self) -> Vec<Bigger> {
        let (Some(name), Some(font), Some(size)) = (
            self.field("name"),
            self.field("fontname"),
            self.field("fontsize"),
        ) else {
            return Vec::new();
        };
        let (outline, shadow) = (self.field("outline"), self.field("shadow"));
        fn get(s: &[String], i: usize) -> &str {
            s.get(i).map(String::as_str).unwrap_or_default()
        }
        let num = |s: &[String], i: Option<usize>| i.and_then(|i| get(s, i).parse::<f64>().ok());
        let styles: Vec<&[String]> = self.styles.iter().map(|(_, s)| s.as_slice()).collect();
        // The dialogue's own style: "Default", else one named as the main
        // one or dialogue, else the first, unless it's named as signs,
        // songs or titles (a track of signs alone: those stay as they are).
        let not_dialogue = |n: &str| {
            n.split(|c: char| !c.is_alphanumeric()).any(|w| {
                let w = w.trim_end_matches('s');
                [
                    "sign", "song", "kara", "karaoke", "title", "op", "ed", "insert", "note", "tl",
                ]
                .contains(&w)
            })
        };
        let named = |s: &&[String]| get(s, name).to_ascii_lowercase();
        let Some(main) = (styles.iter().find(|s| named(s) == "default"))
            .or_else(|| {
                styles.iter().find(|s| {
                    let n = named(s);
                    ["default", "main", "dialog"].iter().any(|w| n.contains(w))
                })
            })
            .or_else(|| styles.first().filter(|s| !not_dialogue(&named(s))))
        else {
            return Vec::new();
        };
        let Some(main_size) = num(main, Some(size)).filter(|s| *s > 0.0) else {
            return Vec::new();
        };
        let share = main_size / self.height;
        if !(TINY..SMALL).contains(&share) {
            return Vec::new();
        }
        let by = DIALOGUE / share;
        let round = |v: f64| (v * 100.0).round() / 100.0;
        (styles.iter())
            .filter(|s| get(s, font).eq_ignore_ascii_case(get(main, font)))
            .filter(|s| {
                num(s, Some(size)).is_some_and(|z| (z - main_size).abs() <= main_size * 0.05)
            })
            .filter(|s| {
                let n = get(s, name);
                !n.is_empty() && !n.contains([',', '='])
            })
            .map(|s| Bigger {
                style: get(s, name).to_owned(),
                fontsize: round(num(s, Some(size)).unwrap_or(main_size) * by),
                outline: num(s, outline).map(|o| round(o * by)),
                shadow: num(s, shadow).map(|o| round(o * by)),
            })
            .collect()
    }
}

/// An ASS header's (`header`: its [Script Info] and styles) dialogue
/// styles made bigger, when its dialogue is small next to the picture
/// (below 6% of its height, but not below 3.5%): up to 7%. None, when it's
/// big enough.
#[cfg(test)]
fn bigger_dialogue(header: &[u8]) -> Vec<Bigger> {
    Header::read(&String::from_utf8_lossy(header)).bigger()
}

/// An ASS header with its small dialogue made bigger (its styles' lines
/// changed, nothing else); None: it's big enough.
pub fn with_bigger_dialogue(header: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(header);
    let h = Header::read(&text);
    let bigger = h.bigger();
    if bigger.is_empty() {
        return None;
    }
    let (name, size) = (h.field("name")?, h.field("fontsize")?);
    let (outline, shadow) = (h.field("outline"), h.field("shadow"));
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    for (n, fields) in &h.styles {
        let Some(b) = bigger.iter().find(|b| fields.get(name) == Some(&b.style)) else {
            continue;
        };
        let mut fields = fields.clone();
        let mut put = |i: Option<usize>, v: Option<f64>| {
            if let (Some(i), Some(v)) = (i, v)
                && let Some(f) = fields.get_mut(i)
            {
                *f = number(v);
            }
        };
        put(Some(size), Some(b.fontsize));
        put(outline, b.outline);
        put(shadow, b.shadow);
        let Some(line) = lines.get_mut(*n) else {
            continue;
        };
        let cr = if line.ends_with('\r') { "\r" } else { "" };
        *line = format!("Style: {}{cr}", fields.join(","));
    }
    Some(lines.join("\n").into_bytes())
}

/// A subtitle file's header (all before its [Events]), if it's ASS.
pub fn file_header(file: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(file);
    let mut at = 0;
    let mut styles = false;
    for line in text.split_inclusive('\n') {
        let l = line
            .trim()
            .trim_start_matches('\u{feff}')
            .to_ascii_lowercase();
        if l == "[events]" {
            break;
        }
        styles |= l.starts_with('[') && l.contains("styles");
        at += line.len();
    }
    styles.then(|| text.as_bytes()[..at].to_vec())
}

/// mpv's style overrides (`sub-ass-style-overrides`) making the small
/// dialogue of a file's ASS tracks (`headers`, by track) bigger, by each
/// style's name. mpv puts them on every track, so a style is made bigger
/// only if every track with a style of its name makes it bigger alike
/// (a file's languages have the same styles, as a rule). Empty: none
/// needs it.
pub fn mpv_overrides(headers: &HashMap<u64, Vec<u8>>) -> String {
    let mut tracks: Vec<&u64> = headers.keys().collect();
    tracks.sort();
    let read: Vec<(Vec<String>, Vec<Bigger>)> = (tracks.iter())
        .map(|t| {
            let h = Header::read(&String::from_utf8_lossy(&headers[*t]));
            (h.names(), h.bigger())
        })
        .collect();
    // Every track with a style of this name makes it about this big.
    let alike = |b: &Bigger| {
        let name = b.style.to_lowercase();
        read.iter()
            .filter(|(names, _)| names.contains(&name))
            .all(|(_, bigger)| {
                bigger.iter().any(|o| {
                    o.style.to_lowercase() == name
                        && (o.fontsize - b.fontsize).abs() <= b.fontsize * 0.02
                })
            })
    };
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for (_, bigger) in &read {
        for b in bigger {
            if !seen.insert(b.style.to_lowercase()) || !alike(b) {
                continue;
            }
            out.push(format!("{}.Fontsize={}", b.style, number(b.fontsize)));
            if let Some(o) = b.outline {
                out.push(format!("{}.Outline={}", b.style, number(o)));
            }
            if let Some(s) = b.shadow {
                out.push(format!("{}.Shadow={}", b.style, number(s)));
            }
        }
    }
    out.join(",")
}

/// A number as a header has it: no ".0", at most two decimals.
fn number(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text alone is as big whatever draws it: Aniyomi's size.
    #[test]
    fn plain_text_is_as_big_everywhere() {
        let aniyomi = 55.0 / 720.0;
        for text in [crate::subs::PLAIN_HEADER, &crate::hls::vtt::ass(&[])] {
            let h = Header::read(text);
            let size = h.field("fontsize").unwrap();
            let size: f64 = h.styles[0].1[size].parse().unwrap();
            assert!((size / h.height - aniyomi).abs() < 1e-9, "{size}");
            assert!(bigger_dialogue(text.as_bytes()).is_empty(), "as it is");
        }
        let phone = include_str!(
            "../mobile/src-tauri/gen/android/app/src/main/java/app/ichioshi/PlayerActivity.kt"
        );
        assert!(phone.contains(r#"setOptionString("sub-font-size", "55")"#));
    }

    const FORMAT: &str = "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
        OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, \
        Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, \
        Encoding";

    fn header(info: &str, styles: &[&str]) -> Vec<u8> {
        let mut h = format!(
            "[Script Info]\r\nScriptType: v4.00+\r\n{info}\r\n\r\n[V4+ Styles]\r\n{FORMAT}\r\n"
        );
        for s in styles {
            h.push_str(&format!("Style: {s}\r\n"));
        }
        h.into_bytes()
    }

    /// Dialogue at 5% of the picture (54 of 1080): its styles (the main
    /// one, its italics, of the same font and size) made 7%, outline and
    /// shadow with them; a sign's style left as it is.
    #[test]
    fn small_dialogue_made_bigger() {
        let h = header(
            "PlayResX: 1920\r\nPlayResY: 1080",
            &[
                "Default,Arial,54,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2.5,0,2,120,120,40,1",
                "Default - Italics,Arial,54,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,-1,0,0,100,100,0,0,1,2.5,0,2,120,120,40,1",
                "Sign - Lamp Street,Lamp Serif,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,8,0,0,0,1",
            ],
        );
        let b = bigger_dialogue(&h);
        assert_eq!(
            b,
            vec![
                Bigger {
                    style: "Default".into(),
                    fontsize: 75.6,
                    outline: Some(3.5),
                    shadow: Some(0.0),
                },
                Bigger {
                    style: "Default - Italics".into(),
                    fontsize: 75.6,
                    outline: Some(3.5),
                    shadow: Some(0.0),
                },
            ]
        );
        let changed = String::from_utf8(with_bigger_dialogue(&h).unwrap()).unwrap();
        assert!(changed.contains(
            "Style: Default,Arial,75.6,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,3.5,0,2,120,120,40,1\r\n"
        ));
        assert!(changed.contains("Style: Default - Italics,Arial,75.6,"));
        assert!(changed.contains(
            "Style: Sign - Lamp Street,Lamp Serif,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,8,0,0,0,1\r\n"
        ));
        assert!(changed.starts_with("[Script Info]\r\nScriptType: v4.00+\r\n"));
        let tracks = HashMap::from([(3, h.clone()), (2, h)]);
        assert_eq!(
            mpv_overrides(&tracks),
            "Default.Fontsize=75.6,Default.Outline=3.5,Default.Shadow=0,\
             Default - Italics.Fontsize=75.6,Default - Italics.Outline=3.5,\
             Default - Italics.Shadow=0"
        );
    }

    /// Dialogue already big enough (fansubs' and earlier releases': about
    /// 7%; 20 of libass's 288 with no size said) left as it is; dialogue
    /// so small its lines must size it, too; a header without styles.
    #[test]
    fn dialogue_big_enough_left_alone() {
        let style = |size: &str| {
            format!(
                "Default,Lamp Sans,{size},&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,20,1"
            )
        };
        for (info, size) in [
            ("PlayResX: 640\r\nPlayResY: 360", "24"),
            ("PlayResX: 1920\r\nPlayResY: 1080", "72"),
            ("", "20"),
            ("PlayResX: 1920\r\nPlayResY: 1080", "30"),
        ] {
            let h = header(info, &[&style(size)]);
            assert_eq!(bigger_dialogue(&h), vec![], "{info} {size}");
            assert_eq!(with_bigger_dialogue(&h), None);
        }
        assert_eq!(mpv_overrides(&HashMap::new()), "");
        assert_eq!(
            bigger_dialogue(b"[Script Info]\nTitle: Night Tide\n"),
            vec![]
        );
    }

    /// The height sizes are measured against, as libass has it: one of
    /// the two said, the other 4:3 (1280 wide: 1024 high); a style named
    /// as the main one when none is "Default".
    #[test]
    fn its_height_when_not_said() {
        // (Width 640 only: 480 high, so 24 is 5%.)
        let h = header(
            "PlayResX: 640",
            &[
                "Main,Lamp Sans,24,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,20,20,20,1",
                "Signs,Lamp Sans,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,8,0,0,0,1",
            ],
        );
        let b = bigger_dialogue(&h);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].style.as_str(), b[0].fontsize), ("Main", 33.6));
        let h = header(
            "PlayResX: 1280",
            &[
                "Dialogue,Lamp Sans,50,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,20,20,20,1",
            ],
        );
        assert_eq!(bigger_dialogue(&h)[0].fontsize, 71.68);
    }

    /// mpv puts its overrides on every track: a style made bigger only
    /// where every track with one of its name makes it bigger alike.
    #[test]
    fn tracks_that_disagree_left_alone() {
        let style = |size: &str| {
            format!(
                "Default,Lamp Sans,{size},&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,20,20,20,1"
            )
        };
        let small = header("PlayResX: 1920\r\nPlayResY: 1080", &[&style("54")]);
        // Big enough already, in other units: 75.6 would be huge on it.
        let other = header("PlayResX: 640\r\nPlayResY: 360", &[&style("26")]);
        let tracks = HashMap::from([(0, other.clone()), (1, small.clone())]);
        assert_eq!(mpv_overrides(&tracks), "");
        // In other units, though small too: a number fits one of them.
        let smaller = header("PlayResX: 640\r\nPlayResY: 360", &[&style("18")]);
        let tracks = HashMap::from([(0, small.clone()), (1, smaller)]);
        assert_eq!(mpv_overrides(&tracks), "");
        // Another language's, a little smaller, in the same units: kept.
        let alike = header("PlayResX: 1920\r\nPlayResY: 1080", &[&style("50")]);
        let tracks = HashMap::from([(0, small.clone()), (1, alike)]);
        assert!(mpv_overrides(&tracks).starts_with("Default.Fontsize=75.6,"));
        // A track without that style doesn't stop it.
        let signs = header(
            "PlayResX: 1920\r\nPlayResY: 1080",
            &[
                "Signs,Lamp Serif,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,8,0,0,0,1",
            ],
        );
        assert_eq!(bigger_dialogue(&signs), vec![]);
        let tracks = HashMap::from([(0, signs), (1, small)]);
        assert!(mpv_overrides(&tracks).starts_with("Default.Fontsize=75.6,"));
    }

    /// A subtitle file's header: all before its events, if it has styles.
    #[test]
    fn a_files_header() {
        let mut file = header(
            "PlayResY: 1080",
            &[
                "Default,Lamp Sans,54,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,20,20,20,1",
            ],
        );
        let head = file.clone();
        file.extend_from_slice(b"\r\n[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Night Tide\r\n");
        let got = file_header(&file).unwrap();
        assert!(got.starts_with(&head));
        assert!(!String::from_utf8_lossy(&got).contains("Events"));
        assert_eq!(bigger_dialogue(&got)[0].fontsize, 75.6);
        assert_eq!(
            file_header(b"1\n00:00:01,000 --> 00:00:02,000\nNight Tide\n"),
            None
        );
    }
}
