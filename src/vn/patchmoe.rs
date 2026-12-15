//! Shiravune's patches (patch.moe): Shiravune runs no store of its own (its
//! games are sold on Steam and elsewhere), and its 18+ patches for them are
//! free on patch.moe, a table of each game's title and its patch's zip.
//! Both its page and its files are behind Cloudflare's check (which turns
//! away anything but a browser, even with its pass), so both are read and
//! downloaded by the browser (web_sign_in).

use anyhow::{Result, bail};

/// One of Shiravune's patches: its game's title, its zip's address, when
/// it came out ("2026/11/26").
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Patch {
    pub title: String,
    pub url: String,
    pub released: String,
}

impl Patch {
    /// Its zip's name ("Lamp_Street_patch.zip").
    pub fn file_name(&self) -> String {
        (self.url.split(['?', '#']).next().unwrap_or(&self.url))
            .rsplit('/')
            .next()
            .unwrap_or("patch.zip")
            .trim()
            .to_owned()
    }
}

/// patch.moe's list (past its age check: its "YES"), read in the browser.
pub async fn patches() -> Result<Vec<Patch>> {
    let got = crate::web_sign_in::browse(crate::web_sign_in::Browse {
        url: "https://www.patch.moe/?flag=1".into(),
        mode: "page".into(),
        cookies: Default::default(),
        cookie_urls: Vec::new(),
        timeout_secs: 45,
        quiet: true,
        save_to: String::new(),
        script: String::new(),
        to_hosts: Vec::new(),
        site_hosts: Vec::new(),
    })
    .await?;
    if !got.error.is_empty() {
        bail!("patch.moe wasn't readable ({})", got.error);
    }
    let found = table(&got.html);
    if found.is_empty() {
        bail!("patch.moe's page listed no patches");
    }
    Ok(found)
}

/// patch.moe's table: each row's title, release and patch link.
pub fn table(html: &str) -> Vec<Patch> {
    let doc = dom_query::Document::from(html);
    let mut out: Vec<Patch> = Vec::new();
    for row in doc.select("tr").iter() {
        let title = row.select("td.title").text().trim().to_owned();
        let Some(href) = row.select("td.patch a[href]").attr("href") else {
            continue;
        };
        let Ok(url) = url::Url::parse("https://www.patch.moe/").and_then(|b| b.join(href.trim()))
        else {
            continue;
        };
        if title.is_empty() || out.iter().any(|p| p.url == url.as_str()) {
            continue;
        }
        out.push(Patch {
            title,
            url: url.to_string(),
            released: row.select("td.release").text().trim().to_owned(),
        });
    }
    out
}

/// A title's words, lower-cased, without punctuation ("Lamp Street:
/// Night" → ["lamp", "street", "night"]).
fn words(t: &str) -> Vec<String> {
    t.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether a patch is for a game of these titles (a visual novel's
/// English, romanized and original titles, its releases'): the same
/// title, or one beginning with the other's whole words ("Lamp Street"
/// and "Lamp Street: Night Edition"), two words at least.
pub fn for_titles(patch: &Patch, titles: &[&str]) -> bool {
    let p = words(&patch.title);
    if p.is_empty() {
        return false;
    }
    titles.iter().map(|t| words(t)).any(|t| {
        !t.is_empty()
            && (t == p
                || (p.len() >= 2 && t.starts_with(&p))
                || (t.len() >= 2 && p.starts_with(&t)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// patch.moe's table read (its rows, past its header), and patches
    /// matched to a visual novel's titles.
    #[test]
    fn patch_moe_table_and_matches() {
        let html = r#"<table class="tbl new"><tbody>
          <tr><th class="title">Title</th><th class="release">Release</th><th class="patch">Patch</th></tr>
          <tr><td class="title">Lamp Street: Night Edition</td><td class="release">2026/12/10</td>
              <td class="patch"><a download="" href="https://download.patch.moe/Lamp_Street_Night_patch.zip ">DLC</a></td></tr>
          <tr><td class="title">Night Tide</td><td class="release">2026/11/26</td>
              <td class="patch"><a download="" href="https://download.patch.moe/Night_Tide_patch_EN.zip">DLC</a></td></tr>
        </tbody></table>"#;
        let list = table(html);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (
                list[0].title.as_str(),
                list[0].released.as_str(),
                list[0].file_name()
            ),
            (
                "Lamp Street: Night Edition",
                "2026/12/10",
                "Lamp_Street_Night_patch.zip".to_owned()
            )
        );
        assert!(for_titles(&list[0], &["Lamp Street: Night Edition"]));
        assert!(for_titles(&list[0], &["Ranpu Doori", "Lamp Street Night"]));
        assert!(for_titles(&list[1], &["Night Tide"]));
        assert!(!for_titles(
            &list[1],
            &["Night Tides of Another Sea", "Plum Lantern"]
        ));
        assert!(
            !for_titles(&list[1], &["Night"]),
            "too short to be a beginning"
        );
        assert!(for_titles(&list[1], &["NIGHT TIDE!"]), "the same words");
    }
}
