//! The app's themes: "Studio" (what it's always looked like) and the
//! others to pick in Settings. Here: which there are, their names and their
//! colours, which the desktop and the phone share. What else a theme
//! changes (shapes, letters, frames, backgrounds, how Continue watching is
//! laid out) is each UI's own: `app/gui/look.rs` and `app/gui/paint.rs` on
//! the desktop, `mobile/src/themes.css` on the phone.
//!
//! Every theme is dark, and keeps the same things in the same places.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A colour as 0xRRGGBBAA.
pub type Rgba = u32;

/// A theme's colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    /// Behind everything.
    pub bg: Rgba,
    /// The sidebar; the phone's bars.
    pub bars: Rgba,
    /// Cards, fields, buttons; and those hovered, or standing out.
    pub surface: Rgba,
    pub surface2: Rgba,
    /// What's over the page (dialogs, menus, tips): never see-through.
    pub raised: Rgba,
    pub line: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub faint: Rgba,
    /// What stands out (the main button, links, what's chosen): its
    /// gradient's two ends, and what's written on it.
    pub accent: Rgba,
    pub accent2: Rgba,
    pub on_accent: Rgba,
    /// How far something's watched, read or downloaded.
    pub progress: Rgba,
    pub green: Rgba,
    pub blue: Rgba,
    pub gold: Rgba,
    pub red: Rgba,
}

macro_rules! looks {
    ($($look:ident $key:literal $name:literal $about:literal
        [$bg:literal $bars:literal $surface:literal $surface2:literal $raised:literal
         $line:literal $text:literal $muted:literal $faint:literal
         $accent:literal $accent2:literal $on:literal
         $progress:literal $green:literal $blue:literal $gold:literal $red:literal];)*) => {
        /// A theme.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        pub enum Look {
            #[default]
            $($look),*
        }

        impl Look {
            pub const ALL: &'static [Look] = &[$(Look::$look),*];

            /// How it's saved (and what the phone's stylesheet calls it).
            pub fn key(self) -> &'static str {
                match self { $(Look::$look => $key),* }
            }

            pub fn name(self) -> &'static str {
                match self { $(Look::$look => $name),* }
            }

            /// What it looks like, in a few words.
            pub fn about(self) -> &'static str {
                match self { $(Look::$look => $about),* }
            }

            pub fn colors(self) -> &'static Colors {
                match self {
                    $(Look::$look => {
                        const C: Colors = Colors {
                            bg: $bg, bars: $bars, surface: $surface, surface2: $surface2,
                            raised: $raised, line: $line, text: $text, muted: $muted,
                            faint: $faint, accent: $accent, accent2: $accent2, on_accent: $on,
                            progress: $progress, green: $green, blue: $blue, gold: $gold,
                            red: $red,
                        };
                        &C
                    }),*
                }
            }
        }
    };
}

looks! {
    Studio "studio" "Studio" "The original look: calm, with violet on near-black"
        [0x0d0f_14ff 0x1114_1bff 0x171b_24ff 0x1f24_30ff 0x171b_24ff
         0x272d_3bff 0xe9ec_f3ff 0x8b94_a8ff 0x5a62_74ff
         0x8b7c_ffff 0x5b8c_ffff 0xffff_ffff
         0x34d3_99ff 0x34d3_99ff 0x60a5_faff 0xfbbf_24ff 0xf871_71ff];
    Glass "glass" "Glass" "Frosted panels lit by the art behind them"
        [0x1014_1cff 0xffff_ff1f 0xffff_ff1c 0xffff_ff30 0x232a_37ff
         0xffff_ff3d 0xffff_ffff 0xdfe5_eeff 0xb4bf_ceff
         0xffff_ffff 0xdfe7_f2ff 0x1014_1cff
         0x8dff_c4ff 0x8dff_c4ff 0x8cc8_ffff 0xffd2_7aff 0xffa3_a3ff];
    Theatre "theatre" "Theater" "Velvet curtains, brass and one bright screen"
        [0x1b08_0dff 0x3a07_0eff 0x2a0c_13ff 0x3d14_1dff 0x2e0e_15ff
         0x6d3a_2cff 0xfbee_d3ff 0xd6b8_96ff 0xa987_63ff
         0xe4b8_66ff 0xc997_3fff 0x2a0a_08ff
         0xffd9_8aff 0xa9d6_8aff 0x9fc0_eeff 0xffd9_8aff 0xff9a_85ff];
    Billboard "billboard" "Billboard" "Edge-to-edge art and big condensed titles"
        [0x0707_08ff 0x0d0d_0fff 0x1717_1aff 0x2222_27ff 0x1b1b_1fff
         0x3333_3aff 0xffff_ffff 0xb9b9_c0ff 0x8080_89ff
         0xffff_ffff 0xffff_ffff 0x0a0a_0bff
         0xff4a_2eff 0x52d9_8bff 0x6fb1_ffff 0xffc9_4dff 0xff6a_55ff];
    LightsOut "lights" "Lights out" "True black, thin type and no boxes"
        [0x0000_00ff 0x0000_00ff 0x0b0b_0bff 0x1818_18ff 0x1212_12ff
         0x2a2a_2aff 0xf4f4_f4ff 0x9a9a_9aff 0x7575_75ff
         0xffff_ffff 0xffff_ffff 0x0000_00ff
         0xffff_ffff 0x9fe0_b4ff 0xa9c9_f5ff 0xecd0_8fff 0xf39a_9aff];
    Neon "neon" "Neon" "Glass tubes on a brick wall at night"
        [0x0b07_16ff 0x0d08_19ff 0x150c_2aff 0x1f12_38ff 0x190f_30ff
         0x5a3c_8aff 0xf7ef_ffff 0xc3b1_e0ff 0x9481_b5ff
         0xff5f_c4ff 0xff3d_b4ff 0x2200_1aff
         0x46f0_ffff 0x5df2_a8ff 0x8df3_ffff 0xffe0_7aff 0xff7a_8fff];
    Terminal "terminal" "Terminal" "Monospace panes and a dense list"
        [0x1618_1dff 0x1618_1dff 0x1b1e_24ff 0x262a_32ff 0x1f22_29ff
         0x4a4f_5cff 0xd8dc_e4ff 0x9aa1_afff 0x7d84_92ff
         0xa5d7_6eff 0xa5d7_6eff 0x1114_0dff
         0xa5d7_6eff 0xa5d7_6eff 0x7cc7_e8ff 0xf0c6_74ff 0xf08a_83ff];
    Sumi "sumi" "Sumi" "Ink on black paper, upright Japanese titles"
        [0x1715_0fff 0x0f0d_09ff 0x211e_17ff 0x2b27_1eff 0x2622_1aff
         0x4b44_36ff 0xf1e9_d8ff 0xbcb0_9aff 0x8f84_70ff
         0xe047_2fff 0xc93a_24ff 0xfff6_eaff
         0xe047_2fff 0xa8c0_8aff 0x9fb8_cfff 0xdcb5_65ff 0xff8a_72ff];
    MangaNight "manga" "Manga night" "White ink on black, screentone and slanted panels"
        [0x0a0a_0aff 0x0a0a_0aff 0x0f0f_0fff 0x2a2a_2aff 0x1414_14ff
         0xffff_ffff 0xffff_ffff 0xcfcf_cfff 0x9a9a_9aff
         0xffe1_00ff 0xffe1_00ff 0x0000_00ff
         0xffe1_00ff 0x8dff_9aff 0x8fd0_ffff 0xffe1_00ff 0xff80_80ff];
    Cockpit "cockpit" "Cockpit" "Cut corners, brackets and instrument marks"
        [0x0a10_13ff 0x0d15_18ff 0x101a_1eff 0x1726_2cff 0x1320_25ff
         0x2d4a_52ff 0xe4f3_f2ff 0x93b3_b6ff 0x6c8a_8eff
         0xff8b_3dff 0xff8b_3dff 0x1a0a_00ff
         0x5fe0_d4ff 0x5fe0_d4ff 0x7cc0_ffff 0xffc4_6bff 0xff7d_6bff];
    Quest "quest" "Quest" "Role-playing game windows and pixel letters"
        [0x0a0c_24ff 0x1a25_70ff 0x1a25_70ff 0x2634_9aff 0x1c27_78ff
         0x7f8f_e8ff 0xffff_ffff 0xc3cb_f5ff 0x97a3_e6ff
         0xffd6_4aff 0xffd6_4aff 0x1a13_00ff
         0x6dee_7cff 0x6dee_7cff 0x8fd0_ffff 0xffd6_4aff 0xff9a_9aff];
    Aurora "aurora" "Aurora" "Soft round shapes under a northern sky"
        [0x0713_2aff 0x050d_20b8 0x96c8_ff1c 0x96c8_ff30 0x1226_4aff
         0xb4dc_ff29 0xf0f8_ffff 0xb3c7_deff 0x86a0_bfff
         0x6ff2_c0ff 0x6cd3_ffff 0x0423_1aff
         0x6ff2_c0ff 0x6ff2_c0ff 0x7cc6_ffff 0xffd9_8aff 0xff9a_a8ff];
    Study "study" "Study" "Books on walnut shelves, leather and brass"
        [0x182a_20ff 0x4a1f_17ff 0x1d31_28ff 0x2843_3aff 0x2239_2eff
         0x5470_5fff 0xf6ec_d6ff 0xcdbf_9fff 0xa39a_7dff
         0xd9ab_55ff 0xb884_2fff 0x2716_04ff
         0xd9ab_55ff 0xa8cf_8aff 0xa5c3_dcff 0xe8bf_66ff 0xf095_7cff];
    Hifi "hifi" "Hi-fi" "Brushed metal, an amber display and meters"
        [0x2224_26ff 0x2325_27ff 0x2a2c_2fff 0x3639_3cff 0x2a2c_2fff
         0x0c0d_0eff 0xf1ef_e9ff 0xb2b0_a9ff 0x8f8d_86ff
         0xffa6_2bff 0xf08a_0cff 0x2412_00ff
         0xffa6_2bff 0x8fe3_88ff 0x8cc4_f5ff 0xffc1_5eff 0xff83_70ff];
    Vhs "vhs" "VHS" "Tape sleeves, scan lines and marker labels"
        [0x0b0b_12ff 0x0e0e_17ff 0x1515_1fff 0x2020_2dff 0x1a1a_26ff
         0x3a3a_50ff 0xf3f3_f8ff 0xb0b0_c4ff 0x7f7f_98ff
         0x3d7b_ffff 0x3d7b_ffff 0xffff_ffff
         0xff3b_52ff 0x4fd0_8aff 0x6ea3_ffff 0xf7c5_2dff 0xff5a_6eff];
    Mochi "mochi" "Mochi" "Puffy shapes, sticker covers and rounded letters"
        [0x2a1c_38ff 0x3d2a_50ff 0x3d2a_50ff 0x4b35_62ff 0x432e_58ff
         0x5b42_74ff 0xfff5_f0ff 0xd9c4_e2ff 0xab93_b8ff
         0xff9e_c4ff 0xff86_b4ff 0x4012_2aff
         0x8ff0_c8ff 0x8ff0_c8ff 0xa9d4_ffff 0xffe0_8aff 0xff9a_9aff];
    BigType "poster" "Big type" "Huge letters, hard lines and one loud color"
        [0x0b0b_0bff 0x0b0b_0bff 0x1414_14ff 0x2222_22ff 0x1616_16ff
         0xf3f3_eeff 0xf3f3_eeff 0xb9b9_b2ff 0x8585_7fff
         0xc8ff_3dff 0xc8ff_3dff 0x0b0b_0bff
         0xc8ff_3dff 0xc8ff_3dff 0x8fc6_ffff 0xffd5_4aff 0xff7f_6bff];
    Magazine "magazine" "Magazine" "A feature spread with a serif headline"
        [0x1411_12ff 0x1411_12ff 0x1b17_18ff 0x2a24_25ff 0x1f1a_1bff
         0x4d44_45ff 0xf7f0_eaff 0xbfb2_abff 0x8d81_7bff
         0xff7a_5cff 0xff7a_5cff 0x220b_05ff
         0xff7a_5cff 0xa3cf_9bff 0xa8c4_e6ff 0xe8c1_77ff 0xff9a_8aff];
    Console "console" "Console" "Big tiles with a bright focus ring"
        [0x2628_2dff 0x1f21_25ff 0x3336_3cff 0x3e42_49ff 0x3336_3cff
         0x4b4f_57ff 0xffff_ffff 0xc4c8_d0ff 0x969b_a6ff
         0x19d3_f3ff 0x19d3_f3ff 0x0025_2cff
         0x19d3_f3ff 0x6fe0_8aff 0x7cc4_ffff 0xffcf_5cff 0xff80_80ff];
    Sakura "sakura" "Sakura night" "Petal shapes, moonlight and falling blossoms"
        [0x1d13_30ff 0x150d_26d0 0xffcd_e41a 0xffcd_e42e 0x3420_4aff
         0xffc3_de42 0xfff3_f8ff 0xdbc0_d8ff 0xae93_b3ff
         0xff9c_c3ff 0xffc3_d8ff 0x4310_2aff
         0xff9c_c3ff 0x9fe6_c0ff 0xb0ca_ffff 0xffd9_8aff 0xff9a_9aff];
    Festival "festival" "Festival" "Paper lanterns and an indigo shop curtain"
        [0x1014_2bff 0x2230_7cff 0x1a20_40ff 0x242c_55ff 0x1f26_49ff
         0x4a54_8aff 0xfff4_e0ff 0xc8c6_d8ff 0x9190_b5ff
         0xffa0_4aff 0xf064_1fff 0x2a0d_00ff
         0xff8a_3cff 0x8fdc_9cff 0x8fb8_ffff 0xffd0_6bff 0xff8a_7aff];
}

impl Look {
    pub fn from_key(key: &str) -> Option<Look> {
        Look::ALL.iter().copied().find(|l| l.key() == key)
    }

    /// Openings and endings on the player's timeline: told at a glance from
    /// what's been played (`progress`; in Studio, `accent`).
    pub fn marked(self) -> Rgba {
        let c = self.colors();
        match self {
            Look::Studio => 0xffc4_5cff,
            // (What's played is gold, orange or yellow there already; or
            // blue's what suits it.)
            Look::Theatre | Look::MangaNight | Look::BigType | Look::Festival => c.blue,
            Look::Study | Look::Magazine | Look::Sakura => c.blue,
            Look::Hifi => c.green,
            Look::Neon | Look::Mochi => c.accent,
            _ => c.gold,
        }
    }

    /// What the player's controls and menus are on, over the picture (each
    /// app makes it a little see-through, but no more than can be read on
    /// over a white frame).
    pub fn player(self) -> Rgba {
        match self {
            Look::Studio => 0x171b_24ff,
            Look::Glass => 0x151b_27ff,
            Look::Theatre => 0x1b08_0dff,
            Look::Billboard => 0x0d0d_0fff,
            Look::LightsOut => 0x0000_00ff,
            Look::Neon => 0x0d08_19ff,
            Look::Terminal => 0x1618_1dff,
            Look::Sumi => 0x1715_0fff,
            Look::MangaNight => 0x0a0a_0aff,
            Look::Cockpit => 0x0d15_18ff,
            Look::Quest => 0x161f_68ff,
            Look::Aurora => 0x0c25_42ff,
            // (Leather.)
            Look::Study => 0x3a18_12ff,
            Look::Hifi => 0x2628_2aff,
            Look::Vhs => 0x0e0e_17ff,
            Look::Mochi => 0x432e_58ff,
            Look::BigType => 0x0b0b_0bff,
            Look::Magazine => 0x1411_12ff,
            Look::Console => 0x2c2f_35ff,
            Look::Sakura => 0x2416_38ff,
            Look::Festival => 0x1a25_58ff,
        }
    }

    /// The color of what's been played on the player's timeline.
    pub fn played(self) -> Rgba {
        match self {
            Look::Studio => self.colors().accent,
            _ => self.colors().progress,
        }
    }

    /// The phone app's: which stylesheet, and its colours.
    pub fn css(self) -> serde_json::Value {
        let c = self.colors();
        serde_json::json!({
            "key": self.key(),
            "vars": {
                "--bg": css(c.bg), "--bars": css(c.bars),
                "--surface": css(c.surface), "--surface2": css(c.surface2),
                "--raised": css(c.raised), "--line": css(c.line),
                "--text": css(c.text), "--muted": css(c.muted), "--faint": css(c.faint),
                "--accent": css(c.accent), "--accent2": css(c.accent2),
                "--on-accent": css(c.on_accent), "--progress": css(c.progress),
                "--green": css(c.green), "--blue": css(c.blue),
                "--gold": css(c.gold), "--red": css(c.red),
                "--played": css(self.played()), "--marked": css(self.marked()),
                "--player": css(self.player()),
            },
        })
    }
}

fn css(c: Rgba) -> String {
    format!("#{c:08x}")
}

impl Serialize for Look {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

/// (A theme this version doesn't have, from a newer one's settings: Studio,
/// rather than settings that can't be read.)
impl<'de> Deserialize<'de> for Look {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = serde_json::Value::deserialize(d)?;
        Ok(key.as_str().and_then(Look::from_key).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `top` over `under`, as red, green and blue (0 to 1).
    fn over(top: Rgba, under: [f64; 3]) -> [f64; 3] {
        let part = |shift: u32| f64::from((top >> shift) & 0xff) / 255.0;
        let a = part(0);
        [24, 16, 8]
            .into_iter()
            .zip(under)
            .map(|(s, u)| part(s) * a + u * (1.0 - a))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    }

    fn light([r, g, b]: [f64; 3]) -> f64 {
        let l = |c: f64| {
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * l(r) + 0.7152 * l(g) + 0.0722 * l(b)
    }

    /// How well one reads on the other (WCAG's contrast: 1 to 21).
    fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Every theme is dark, and what's written in it can be read: on the
    /// page, on its cards and in its dialogs.
    #[test]
    fn every_theme_is_dark_and_readable() {
        for look in Look::ALL {
            let c = look.colors();
            let name = look.name();
            let bg = over(c.bg, [0.0; 3]);
            assert_eq!(c.bg & 0xff, 0xff, "{name}'s background is see-through");
            assert_eq!(c.raised & 0xff, 0xff, "{name}'s dialogs are see-through");
            assert!(light(bg) < 0.05, "{name} isn't dark");
            for (place, under) in [
                ("the page", bg),
                ("bars", over(c.bars, bg)),
                ("cards", over(c.surface, bg)),
                ("dialogs", over(c.raised, bg)),
            ] {
                assert!(light(under) < 0.08, "{name}: {place} aren't dark");
                for (what, color, least) in [
                    ("text", c.text, 9.0),
                    ("muted text", c.muted, 4.5),
                    // (Studio's are as they've always been.)
                    (
                        "faint text",
                        c.faint,
                        if *look == Look::Studio { 2.6 } else { 3.6 },
                    ),
                    ("links", c.accent, 3.6),
                    ("green", c.green, 4.5),
                    ("blue", c.blue, 4.5),
                    ("gold", c.gold, 4.5),
                    ("red", c.red, 4.5),
                ] {
                    let got = contrast(over(color, under), under);
                    assert!(got >= least, "{name}: {what} on {place}: {got:.2}");
                }
            }
            for end in [c.accent, c.accent2] {
                let end = over(end, bg);
                let got = contrast(over(c.on_accent, end), end);
                assert!(got >= 3.0, "{name}: on its accent: {got:.2}");
            }
        }
    }

    /// The player's panels are read on over any frame, a white one too (and
    /// its smaller text there no worse than Studio's).
    #[test]
    fn the_player_is_read_over_any_frame() {
        for look in Look::ALL {
            let (c, name) = (look.colors(), look.name());
            let studio = *look == Look::Studio;
            for frame in [0.0, 1.0] {
                let panel = over(look.player() - 0x19, [frame; 3]);
                for (what, color, least) in [
                    ("text", c.text, 7.0),
                    // (Studio's are as they've always been.)
                    ("muted text", c.muted, if studio { 4.2 } else { 4.5 }),
                    ("faint text", c.faint, if studio { 2.1 } else { 3.0 }),
                    ("what's chosen", c.accent, 3.0),
                ] {
                    let got = contrast(over(color, panel), panel);
                    assert!(got >= least, "{name}: {what} over {frame}: {got:.2}");
                }
            }
        }
    }

    /// On the player's timeline, an opening is told from what's played
    /// around it, played or not yet, and both from what isn't.
    #[test]
    fn openings_stand_out_on_the_timeline() {
        for look in Look::ALL {
            let name = look.name();
            let black = [0.02; 3];
            // (See-through: half in Studio, 64% in the others.)
            let to_come = if *look == Look::Studio { 0x80 } else { 0x5c };
            let shades = [
                ("played", over(look.played(), black)),
                ("an opening", over(look.marked(), black)),
                ("an opening to come", over(look.marked() - to_come, black)),
                ("the rest", over(0xffff_ff3d, black)),
            ];
            for (i, (a, x)) in shades.iter().enumerate() {
                assert!(
                    *a == "the rest" || contrast(*x, black) >= 3.0,
                    "{name}: {a}"
                );
                for (b, y) in &shades[i + 1..] {
                    let apart: f64 = x.iter().zip(y).map(|(x, y)| (x - y).powi(2)).sum();
                    assert!(
                        apart.sqrt() >= 0.24,
                        "{name}: {a} and {b} look alike ({:.2})",
                        apart.sqrt()
                    );
                }
            }
        }
    }

    #[test]
    fn themes_are_saved_by_their_keys() {
        let mut keys: Vec<_> = Look::ALL.iter().map(|l| l.key()).collect();
        for l in Look::ALL {
            let saved = serde_json::to_string(l).unwrap();
            assert_eq!(serde_json::from_str::<Look>(&saved).unwrap(), *l);
        }
        // One from a newer version, or nonsense: Studio.
        for odd in ["\"seaside\"", "7", "null"] {
            assert_eq!(serde_json::from_str::<Look>(odd).unwrap(), Look::Studio);
        }
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 21);
    }
}
