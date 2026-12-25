//! What a theme changes on the desktop besides its colours: its letters,
//! how round things are, how much room there is, and how the library's laid
//! out. Its frames and backgrounds are drawn in `paint`.

use std::cell::Cell;
use std::sync::LazyLock;

use iced::font::{Family, Weight};
use iced::{Color, Font};

pub(super) use crate::look::Look;
use crate::look::Rgba;

// The theme pages are drawn in: kept for the thread that draws (the app's,
// or a test's), as the window's width is (`style::set_width`).
thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static NOW: Cell<Look> = const { Cell::new(Look::Studio) };
}

pub(super) fn now() -> Look {
    NOW.with(Cell::get)
}

pub(super) fn set(look: Look) {
    NOW.with(|n| n.set(look));
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static BESIDE: Cell<bool> = const { Cell::new(true) };
}

/// Whether pages are beside the sidebar (with a controller, they have the
/// window's whole width).
pub(super) fn beside_sidebar() -> bool {
    BESIDE.with(Cell::get)
}

pub(super) fn set_beside_sidebar(on: bool) {
    BESIDE.with(|b| b.set(on));
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static MINIATURE: Cell<bool> = const { Cell::new(false) };
}

/// Whether it's a small picture of the app that's being made (for the
/// themes to pick from).
pub(super) fn miniature() -> bool {
    MINIATURE.with(Cell::get)
}

pub(super) fn set_miniature(on: bool) {
    MINIATURE.with(|m| m.set(on));
}

/// Ichioshi's own look: pages as they've always been.
pub(super) fn studio() -> bool {
    now() == Look::Studio
}

pub(super) fn color(c: Rgba) -> Color {
    let [r, g, b, a] = c.to_be_bytes();
    Color::from_rgba8(r, g, b, f32::from(a) / 255.0)
}

/// How "Continue watching" is laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Shelf {
    /// Cards side by side, scrolled sideways: their width and height.
    Row(f32, f32),
    /// Three side by side, as wide as there's room for (or fewer in a
    /// small window), this high; the rest after them.
    Columns(f32),
    /// The first big, the next three small under it.
    Stage,
    /// The first across the page, edge to edge; the next three over its
    /// bottom.
    Banner,
    /// The first big on the left, the next three down the right.
    Beside,
    /// Lines, two side by side.
    Lines,
    /// The first's picture beside its title; the next three under it.
    Feature,
}

/// A theme's shapes and letters.
#[derive(Debug, Clone, Copy)]
pub(super) struct Desk {
    /// The letters everything's in: regular, medium, semi-bold, bold.
    pub body: [Font; 4],
    /// Titles' and headings'.
    pub display: Font,
    /// How big its letters are set, against Inter's sizes (some are
    /// small for their size, some wide).
    pub scale: f32,
    /// A page's title, and a section's.
    pub title: f32,
    pub heading: f32,
    /// Their lines' height, against their size.
    pub leading: f32,
    /// Corners, against Studio's.
    pub round: f32,
    /// What's round-ended in Studio (chips, tags): its corners.
    pub pill: f32,
    /// Posters' corners.
    pub cover: f32,
    /// The sidebar, with the gap around it when it stands free.
    pub sidebar: f32,
    pub float: f32,
    /// A page's side margins.
    pub side: f32,
    /// Posters: their size, and the gaps across and down.
    pub poster: (f32, f32),
    pub gaps: (f32, f32),
    pub shelf: Shelf,
}

const fn font(name: &'static str, weight: Weight) -> Font {
    Font {
        family: Family::Name(name),
        weight,
        ..Font::DEFAULT
    }
}

/// Regular, medium, semi-bold and bold, of one family.
const fn four(name: &'static str, w: [Weight; 4]) -> [Font; 4] {
    [
        font(name, w[0]),
        font(name, w[1]),
        font(name, w[2]),
        font(name, w[3]),
    ]
}

use Weight::{
    Black, Bold, ExtraBold, ExtraLight, Light, Medium, Normal as Regular, Semibold as Semi,
};

const PLAIN: [Weight; 4] = [Regular, Medium, Semi, Bold];
const ROUND: f32 = 999.0;

const STUDIO: Desk = Desk {
    body: four("Inter", PLAIN),
    display: font("Inter", Bold),
    scale: 1.0,
    title: 30.0,
    heading: 18.0,
    leading: 1.2,
    round: 1.0,
    pill: ROUND,
    cover: 12.0,
    sidebar: 236.0,
    float: 0.0,
    side: 36.0,
    poster: (176.0, 250.0),
    gaps: (24.0, 28.0),
    shelf: Shelf::Row(360.0, 170.0),
};

/// The theme pages are drawn in.
pub(super) fn desk() -> &'static Desk {
    match now() {
        Look::Studio => &STUDIO,
        Look::Glass => {
            const D: Desk = Desk {
                body: four("Figtree", PLAIN),
                display: font("Figtree", Bold),
                scale: 1.04,
                title: 34.0,
                heading: 20.0,
                round: 1.6,
                cover: 18.0,
                sidebar: 258.0,
                float: 16.0,
                side: 28.0,
                gaps: (18.0, 20.0),
                shelf: Shelf::Row(376.0, 196.0),
                ..STUDIO
            };
            &D
        }
        Look::Theatre => {
            const D: Desk = Desk {
                body: four("Jost", [Regular, Medium, Semi, Semi]),
                display: font("Playfair Display", Bold),
                scale: 1.06,
                title: 40.0,
                heading: 21.0,
                round: 0.4,
                pill: 4.0,
                cover: 2.0,
                sidebar: 250.0,
                side: 44.0,
                gaps: (24.0, 30.0),
                shelf: Shelf::Stage,
                ..STUDIO
            };
            &D
        }
        Look::Billboard => {
            const D: Desk = Desk {
                body: four("Archivo", [Regular, Medium, Semi, Semi]),
                display: font("Archivo Narrow", Bold),
                title: 30.0,
                heading: 20.0,
                round: 0.6,
                pill: 6.0,
                cover: 6.0,
                sidebar: 226.0,
                side: 40.0,
                gaps: (12.0, 24.0),
                shelf: Shelf::Banner,
                ..STUDIO
            };
            &D
        }
        Look::LightsOut => {
            const D: Desk = Desk {
                body: four("Hanken Grotesk", [Light, Regular, Medium, Medium]),
                display: font("Hanken Grotesk", ExtraLight),
                scale: 1.06,
                title: 52.0,
                heading: 22.0,
                leading: 1.1,
                round: 0.0,
                pill: 0.0,
                cover: 2.0,
                sidebar: 224.0,
                side: 52.0,
                gaps: (34.0, 40.0),
                shelf: Shelf::Beside,
                ..STUDIO
            };
            &D
        }
        Look::Neon => {
            const D: Desk = Desk {
                body: four("Quicksand", [Medium, Semi, Bold, Bold]),
                display: font("Tilt Neon", Regular),
                scale: 1.02,
                title: 48.0,
                heading: 23.0,
                round: 1.2,
                cover: 14.0,
                sidebar: 242.0,
                gaps: (26.0, 30.0),
                shelf: Shelf::Columns(176.0),
                ..STUDIO
            };
            &D
        }
        Look::Terminal => {
            const D: Desk = Desk {
                body: four("JetBrains Mono", [Regular, Medium, Bold, Bold]),
                display: font("JetBrains Mono", Bold),
                scale: 0.92,
                title: 22.0,
                heading: 15.0,
                round: 0.0,
                pill: 0.0,
                cover: 0.0,
                sidebar: 252.0,
                float: 16.0,
                side: 24.0,
                gaps: (24.0, 0.0),
                shelf: Shelf::Lines,
                ..STUDIO
            };
            &D
        }
        Look::Sumi => {
            const D: Desk = Desk {
                body: four("Zen Kaku Gothic New", [Regular, Medium, Bold, Bold]),
                display: font("Shippori Mincho", ExtraBold),
                scale: 1.04,
                title: 52.0,
                heading: 22.0,
                round: 0.2,
                pill: 2.0,
                cover: 0.0,
                sidebar: 240.0,
                side: 48.0,
                poster: (166.0, 236.0),
                gaps: (30.0, 34.0),
                shelf: Shelf::Columns(214.0),
                ..STUDIO
            };
            &D
        }
        Look::MangaNight => {
            const D: Desk = Desk {
                body: four("Zen Kaku Gothic New", [Medium, Bold, Bold, Black]),
                display: font("Dela Gothic One", Regular),
                scale: 1.04,
                title: 58.0,
                heading: 18.0,
                round: 0.0,
                pill: 0.0,
                cover: 0.0,
                sidebar: 242.0,
                side: 32.0,
                gaps: (24.0, 30.0),
                shelf: Shelf::Columns(230.0),
                ..STUDIO
            };
            &D
        }
        Look::Cockpit => {
            const D: Desk = Desk {
                body: four("Chakra Petch", PLAIN),
                display: font("Chakra Petch", Semi),
                scale: 1.02,
                title: 38.0,
                heading: 18.0,
                round: 0.0,
                pill: 0.0,
                cover: 0.0,
                sidebar: 244.0,
                side: 30.0,
                gaps: (22.0, 26.0),
                shelf: Shelf::Beside,
                ..STUDIO
            };
            &D
        }
        Look::Quest => {
            const D: Desk = Desk {
                body: [font("DotGothic16", Regular); 4],
                display: font("Pixelify Sans", Semi),
                scale: 1.1,
                title: 40.0,
                heading: 23.0,
                round: 0.25,
                pill: 0.0,
                cover: 0.0,
                sidebar: 256.0,
                float: 22.0,
                side: 28.0,
                poster: (172.0, 244.0),
                gaps: (24.0, 28.0),
                shelf: Shelf::Columns(226.0),
                ..STUDIO
            };
            &D
        }
        Look::Aurora => {
            const D: Desk = Desk {
                body: four("Outfit", [Light, Regular, Medium, Semi]),
                display: font("Outfit", Light),
                scale: 1.06,
                title: 48.0,
                heading: 22.0,
                round: 2.2,
                cover: 28.0,
                sidebar: 238.0,
                gaps: (26.0, 30.0),
                shelf: Shelf::Row(370.0, 190.0),
                ..STUDIO
            };
            &D
        }
        Look::Study => {
            const D: Desk = Desk {
                body: four("Alegreya Sans", [Regular, Medium, Bold, Bold]),
                display: font("Cormorant Garamond", Semi),
                scale: 1.14,
                title: 50.0,
                heading: 27.0,
                leading: 1.05,
                round: 0.5,
                pill: 5.0,
                cover: 4.0,
                sidebar: 246.0,
                side: 40.0,
                gaps: (30.0, 26.0),
                shelf: Shelf::Row(366.0, 192.0),
                ..STUDIO
            };
            &D
        }
        Look::Hifi => {
            const D: Desk = Desk {
                body: four("Saira", [Regular, Medium, Medium, Semi]),
                display: font("Saira", Medium),
                scale: 1.02,
                title: 34.0,
                heading: 17.0,
                round: 0.7,
                pill: 7.0,
                cover: 5.0,
                sidebar: 250.0,
                side: 30.0,
                gaps: (22.0, 26.0),
                shelf: Shelf::Columns(196.0),
                ..STUDIO
            };
            &D
        }
        Look::Vhs => {
            const D: Desk = Desk {
                body: four("Archivo Narrow", [Medium, Medium, Semi, Bold]),
                display: font("VT323", Regular),
                scale: 1.1,
                title: 58.0,
                heading: 28.0,
                leading: 0.95,
                round: 0.3,
                pill: 3.0,
                cover: 2.0,
                sidebar: 238.0,
                side: 32.0,
                gaps: (24.0, 28.0),
                shelf: Shelf::Row(366.0, 200.0),
                ..STUDIO
            };
            &D
        }
        Look::Mochi => {
            const D: Desk = Desk {
                body: four("Baloo 2", [Medium, Semi, Bold, ExtraBold]),
                display: font("Baloo 2", ExtraBold),
                scale: 1.08,
                title: 44.0,
                heading: 24.0,
                leading: 1.15,
                round: 1.9,
                cover: 24.0,
                sidebar: 252.0,
                float: 16.0,
                side: 32.0,
                gaps: (24.0, 28.0),
                shelf: Shelf::Row(366.0, 196.0),
                ..STUDIO
            };
            &D
        }
        Look::BigType => {
            const D: Desk = Desk {
                body: four("Archivo", [Medium, Medium, Semi, ExtraBold]),
                display: font("Anton", Regular),
                title: 128.0,
                heading: 25.0,
                leading: 0.98,
                round: 0.0,
                pill: 0.0,
                cover: 0.0,
                sidebar: 250.0,
                side: 24.0,
                gaps: (0.0, 0.0),
                shelf: Shelf::Columns(240.0),
                ..STUDIO
            };
            &D
        }
        Look::Magazine => {
            const D: Desk = Desk {
                body: four("Instrument Sans", [Regular, Medium, Medium, Semi]),
                display: font("Instrument Serif", Regular),
                title: 70.0,
                heading: 30.0,
                leading: 1.0,
                round: 0.0,
                cover: 0.0,
                sidebar: 226.0,
                side: 48.0,
                gaps: (28.0, 36.0),
                shelf: Shelf::Feature,
                ..STUDIO
            };
            &D
        }
        Look::Console => {
            const D: Desk = Desk {
                body: four("M PLUS Rounded 1c", [Medium, Medium, Bold, ExtraBold]),
                display: font("M PLUS Rounded 1c", ExtraBold),
                title: 34.0,
                heading: 20.0,
                leading: 1.25,
                round: 1.4,
                cover: 16.0,
                sidebar: 116.0,
                side: 40.0,
                gaps: (24.0, 28.0),
                shelf: Shelf::Row(236.0, 236.0),
                ..STUDIO
            };
            &D
        }
        Look::Sakura => {
            const D: Desk = Desk {
                body: four("Zen Maru Gothic", [Medium, Medium, Bold, Bold]),
                display: font("Kaisei Decol", Bold),
                scale: 1.03,
                title: 46.0,
                heading: 23.0,
                round: 1.5,
                pill: 18.0,
                cover: 30.0,
                sidebar: 240.0,
                side: 38.0,
                gaps: (26.0, 30.0),
                shelf: Shelf::Row(366.0, 190.0),
                ..STUDIO
            };
            &D
        }
        Look::Festival => {
            const D: Desk = Desk {
                body: four("Zen Kaku Gothic New", [Medium, Bold, Bold, Black]),
                display: font("Yuji Syuku", Regular),
                scale: 1.04,
                title: 50.0,
                heading: 26.0,
                round: 0.7,
                pill: 14.0,
                cover: 8.0,
                sidebar: 248.0,
                side: 38.0,
                gaps: (26.0, 32.0),
                shelf: Shelf::Row(366.0, 190.0),
                ..STUDIO
            };
            &D
        }
    }
}

/// Iced's own theme, for what's drawn in its colors (a field's cursor,
/// sliders).
pub(super) fn iced_theme(look: Look) -> iced::Theme {
    use iced::theme::Palette;
    static MADE: LazyLock<Vec<iced::Theme>> = LazyLock::new(|| {
        Look::ALL
            .iter()
            .map(|look| {
                let c = look.colors();
                iced::Theme::custom(
                    look.key(),
                    Palette {
                        background: color(c.bg),
                        text: color(c.text),
                        primary: color(c.accent),
                        success: color(c.green),
                        warning: color(c.gold),
                        danger: color(c.red),
                    },
                )
            })
            .collect()
    });
    match look {
        Look::Studio => iced::Theme::Dark,
        _ => MADE[look as usize].clone(),
    }
}

macro_rules! theme_fonts {
    ($($name:literal)*) => {
        /// The themes' letters (built in; assets/fonts/README.md says where
        /// they're from).
        pub(super) const THEME_FONTS: &[&[u8]] = &[
            $(include_bytes!(concat!("../../../assets/fonts/themes/", $name, ".ttf"))),*
        ];
    };
}

theme_fonts! {
    "AlegreyaSans-400"
    "AlegreyaSans-500"
    "AlegreyaSans-700"
    "Anton-400"
    "Archivo-400"
    "Archivo-500"
    "Archivo-600"
    "Archivo-800"
    "ArchivoNarrow-500"
    "ArchivoNarrow-600"
    "ArchivoNarrow-700"
    "Baloo2-500"
    "Baloo2-600"
    "Baloo2-700"
    "Baloo2-800"
    "ChakraPetch-400"
    "ChakraPetch-500"
    "ChakraPetch-600"
    "ChakraPetch-700"
    "CormorantGaramond-600"
    "CormorantGaramond-700"
    "DelaGothicOne-400"
    "DotGothic16-400"
    "Doto-900"
    "Figtree-400"
    "Figtree-500"
    "Figtree-600"
    "Figtree-700"
    "HankenGrotesk-200"
    "HankenGrotesk-300"
    "HankenGrotesk-400"
    "HankenGrotesk-500"
    "InstrumentSans-400"
    "InstrumentSans-500"
    "InstrumentSans-600"
    "InstrumentSerif-400"
    "JetBrainsMono-400"
    "JetBrainsMono-500"
    "JetBrainsMono-700"
    "Jost-400"
    "Jost-500"
    "Jost-600"
    "KaiseiDecol-700"
    "MPLUSRounded1c-500"
    "MPLUSRounded1c-700"
    "MPLUSRounded1c-800"
    "Outfit-300"
    "Outfit-400"
    "Outfit-500"
    "Outfit-600"
    "PermanentMarker-400"
    "PixelifySans-600"
    "PlayfairDisplay-700"
    "Quicksand-500"
    "Quicksand-600"
    "Quicksand-700"
    "Saira-400"
    "Saira-500"
    "Saira-600"
    "ShipporiMincho-600"
    "ShipporiMincho-800"
    "TiltNeon-400"
    "VT323-400"
    "YujiSyuku-400"
    "ZenKakuGothicNew-400"
    "ZenKakuGothicNew-500"
    "ZenKakuGothicNew-700"
    "ZenKakuGothicNew-900"
    "ZenMaruGothic-500"
    "ZenMaruGothic-700"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every font a theme asks for is built in, in that weight (one that
    /// wasn't would be drawn in some other font, without a word).
    #[test]
    fn themes_have_their_fonts() {
        let have: Vec<(String, u16)> = THEME_FONTS
            .iter()
            .chain(super::super::style::FONTS.iter())
            .flat_map(|bytes| names(bytes))
            .collect();
        for look in Look::ALL {
            set(*look);
            let d = desk();
            for f in d.body.iter().chain([&d.display]) {
                let Family::Name(name) = f.family else {
                    panic!("{look:?}: {f:?}")
                };
                let weight = match f.weight {
                    ExtraLight => 200,
                    Light => 300,
                    Regular => 400,
                    Medium => 500,
                    Semi => 600,
                    Bold => 700,
                    ExtraBold => 800,
                    _ => 900,
                };
                assert!(
                    have.iter().any(|(n, w)| n == name && *w == weight),
                    "{look:?}: no {name} {weight}"
                );
            }
        }
        set(Look::Studio);
    }

    /// A font file's family names, and its weight.
    fn names(font: &[u8]) -> Vec<(String, u16)> {
        let u16_at = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]);
        let u32_at = |at: usize| (usize::from(u16_at(at)) << 16) | usize::from(u16_at(at + 2));
        let table = |tag: &[u8]| {
            (0..usize::from(u16_at(4)))
                .map(|i| 12 + i * 16)
                .find(|at| &font[*at..at + 4] == tag)
                .map(|at| u32_at(at + 8))
                .unwrap()
        };
        let weight = u16_at(table(b"OS/2") + 4);
        let name = table(b"name");
        let text = name + usize::from(u16_at(name + 4));
        (0..usize::from(u16_at(name + 2)))
            .map(|i| name + 6 + i * 12)
            .filter(|at| u16_at(*at) == 3 && matches!(u16_at(at + 6), 1 | 16))
            .map(|at| {
                let from = text + usize::from(u16_at(at + 10));
                let len = usize::from(u16_at(at + 8));
                let units: Vec<u16> = (from..from + len).step_by(2).map(u16_at).collect();
                (String::from_utf16_lossy(&units), weight)
            })
            .collect()
    }
}
