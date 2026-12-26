//! AniSkip (api.aniskip.com): where an episode's opening, ending and recap
//! are, by its MyAnimeList ID and number, as people marked them while
//! watching. Each mark is for an episode of some length (releases differ by
//! a few seconds of logos, or a preview), so those for one as long as the
//! episode played (within a few seconds) are used; the player skips by
//! them as by its chapters, for episodes whose file doesn't say.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::player::{Chapter, Part};

/// A stand-in for the service, for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub static BASE: Mutex<Option<String>> = Mutex::new(None);

fn base() -> String {
    #[cfg(test)]
    {
        if let Some(b) = BASE.lock().unwrap().clone() {
            return b;
        }
        return "http://127.0.0.1:9".into();
    }
    #[allow(unreachable_code)]
    "https://api.aniskip.com".into()
}

/// How far an episode's length may be from a mark's for the mark to fit.
const FITS_WITHIN: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Opening,
    Ending,
    Recap,
}

/// A part of an episode, marked: where it starts and ends, in an episode
/// of what length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skip {
    pub kind: Kind,
    pub start: f64,
    pub end: f64,
    pub length: f64,
}

fn read(body: &Value) -> Vec<Skip> {
    body["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let kind = match r["skipType"].as_str()? {
                "op" | "mixed-op" => Kind::Opening,
                "ed" | "mixed-ed" => Kind::Ending,
                "recap" => Kind::Recap,
                _ => return None,
            };
            let (start, end) = (
                r["interval"]["startTime"].as_f64()?,
                r["interval"]["endTime"].as_f64()?,
            );
            (end > start).then_some(Skip {
                kind,
                start,
                end,
                length: r["episodeLength"].as_f64().unwrap_or(0.0),
            })
        })
        .collect()
}

/// An episode's marks, all of them (whatever lengths they're for); kept a
/// day.
/// Marks kept: by where they're from (a stand-in's, in tests), the
/// episode; when they came.
type Kept = HashMap<(String, u64, u32), (Instant, Vec<Skip>)>;

pub async fn times(http: &reqwest::Client, mal: u64, episode: u32) -> Result<Vec<Skip>> {
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let key = (base(), mal, episode);
    if let Some((at, found)) = KEPT.lock().unwrap().get_or_insert_default().get(&key)
        && at.elapsed() < Duration::from_secs(24 * 3600)
    {
        return Ok(found.clone());
    }
    let url = format!(
        "{}/v2/skip-times/{mal}/{episode}?types[]=op&types[]=ed&types[]=mixed-op&types[]=mixed-ed&types[]=recap&episodeLength=0",
        base()
    );
    let resp = http
        .get(url)
        .header(
            reqwest::header::USER_AGENT,
            concat!("Ichioshi/", env!("CARGO_PKG_VERSION")),
        )
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .context("couldn't reach AniSkip")?;
    // Nothing marked: 404, "found": false.
    let found = if resp.status() == reqwest::StatusCode::NOT_FOUND {
        Vec::new()
    } else {
        let body: Value = resp
            .error_for_status()
            .context("AniSkip refused the request")?
            .json()
            .await
            .context("AniSkip sent an unexpected response")?;
        read(&body)
    };
    KEPT.lock()
        .unwrap()
        .get_or_insert_default()
        .insert(key, (Instant::now(), found.clone()));
    Ok(found)
}

/// The marks that fit an episode `length` seconds long: each kind's whose
/// episode was nearest that long (within a few seconds), in order.
pub fn fitting(all: &[Skip], length: f64) -> Vec<Skip> {
    let mut out: Vec<Skip> = Vec::new();
    for kind in [Kind::Recap, Kind::Opening, Kind::Ending] {
        let best = all
            .iter()
            .filter(|s| s.kind == kind && (s.length - length).abs() <= FITS_WITHIN)
            .min_by(|a, b| {
                (a.length - length)
                    .abs()
                    .total_cmp(&(b.length - length).abs())
            });
        if let Some(s) = best {
            out.push(*s);
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    // (Overlapping marks: the earlier one's kept.)
    let mut kept: Vec<Skip> = Vec::new();
    for s in out {
        if kept.last().is_none_or(|k| s.start >= k.end - 0.5) {
            kept.push(s);
        }
    }
    kept
}

/// Chapters for an episode `length` long from its marks: the opening and
/// ending (and a recap) as parts, the rest between them as the episode's;
/// what's after the ending, if more than a moment, its preview.
pub fn chapters(marks: &[Skip], length: f64) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = Vec::new();
    let mut at = 0.0;
    let push = |title: &str, start: f64, part: Part, out: &mut Vec<Chapter>| {
        out.push(Chapter {
            title: title.to_owned(),
            start,
            part,
        });
    };
    for m in marks {
        if m.start > at + 1.0 {
            push("Episode", at, Part::Other, &mut out);
        }
        let (title, part) = match m.kind {
            Kind::Opening => ("Opening", Part::Opening),
            Kind::Ending => ("Ending", Part::Ending),
            Kind::Recap => ("Recap", Part::Other),
        };
        push(title, m.start.max(0.0), part, &mut out);
        at = m.end;
    }
    if !out.is_empty() && at < length - 1.0 {
        let after_ending = marks.last().is_some_and(|m| m.kind == Kind::Ending);
        if after_ending {
            push("Preview", at, Part::Preview, &mut out);
        } else {
            push("Episode", at, Part::Other, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fits_marks_to_the_episode() {
        let body = json!({"found": true, "results": [
            {"interval": {"startTime": 3.2, "endTime": 93.2}, "skipType": "op", "episodeLength": 1559.9},
            {"interval": {"startTime": 1417.1, "endTime": 1507.1}, "skipType": "ed", "episodeLength": 1510.1},
            {"interval": {"startTime": 1467.0, "endTime": 1557.0}, "skipType": "ed", "episodeLength": 1560.4},
            {"interval": {"startTime": 58.7, "endTime": 148.7}, "skipType": "mixed-op", "episodeLength": 1470.0},
        ]});
        let all = read(&body);
        assert_eq!(all.len(), 4);
        // A 1560-second release: its own opening and ending, not another's.
        let fit = fitting(&all, 1560.0);
        let got: Vec<(Kind, f64)> = fit.iter().map(|s| (s.kind, s.start)).collect();
        assert_eq!(got, [(Kind::Opening, 3.2), (Kind::Ending, 1467.0)]);
        let ch = chapters(&fit, 1560.0);
        let names: Vec<(&str, f64)> = ch.iter().map(|c| (c.title.as_str(), c.start)).collect();
        assert_eq!(
            names,
            [
                ("Episode", 0.0),
                ("Opening", 3.2),
                ("Episode", 93.2),
                ("Ending", 1467.0),
                ("Preview", 1557.0)
            ]
        );
        assert_eq!(ch[1].part, Part::Opening);
        // A release of a length nobody marked: nothing (not someone else's).
        assert!(fitting(&all, 1420.0).is_empty());
    }
}
