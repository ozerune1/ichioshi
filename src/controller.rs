//! Controllers (a Steam Deck's, a gamepad's): the controller UI's settings,
//! and what kind of controller one is, for the names of its buttons in the
//! UI's hints (✕ on a PlayStation's, B where an Xbox's A is on a
//! Nintendo's). The desktop app reads them (gui/pad.rs) and draws for them
//! (gui/controller.rs).
//!
//! Through Steam (a Steam Deck's Game Mode, any controller Steam Input
//! handles) a controller shows up as Steam's own virtual one, an Xbox's in
//! all but name; Steam says what's really behind each in a file of its
//! own, as SDL reads it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// When the controller UI is up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Once a controller's used, until the mouse is.
    #[default]
    Auto,
    Always,
    /// Never; controllers are left alone.
    Off,
}

/// A controller maker's layout: what its buttons are called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Family {
    /// A, B, X, Y; LB, RB, LT, RT (and any other controller's).
    #[default]
    Xbox,
    /// ✕, ○, □, △; L1, R1, L2, R2.
    PlayStation,
    /// B, A, Y, X (A on the right); L, R, ZL, ZR.
    Nintendo,
    /// A, B, X, Y; L1, R1, L2, R2.
    SteamDeck,
}

impl Family {
    pub const ALL: [Family; 4] = [
        Family::Xbox,
        Family::PlayStation,
        Family::Nintendo,
        Family::SteamDeck,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Family::Xbox => "Xbox",
            Family::PlayStation => "PlayStation",
            Family::Nintendo => "Nintendo",
            Family::SteamDeck => "Steam Deck",
        }
    }
}

/// The controller UI's settings, saved with the app's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// How big it's drawn, in percent of the usual (a Steam Deck's screen
    /// is small and held at arm's length).
    pub size: u32,
    /// The buttons' names: these, or (None) the controller's own.
    pub labels: Option<Family>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            size: 115,
            labels: None,
        }
    }
}

/// The sizes to choose from (percent).
pub const SIZES: [u32; 3] = [100, 115, 130];

const SONY: u16 = 0x054c;
const NINTENDO: u16 = 0x057e;
const MICROSOFT: u16 = 0x045e;
const VALVE: u16 = 0x28de;
const STEAM_DECK: u16 = 0x1205;
const STEAM_VIRTUAL: u16 = 0x11ff;
/// What Steam's virtual controller called itself once (on Linux).
const XBOX_360: u16 = 0x028e;

/// A controller's family by its USB maker and model, else its name; None
/// if neither says.
pub fn classify(vendor: Option<u16>, product: Option<u16>, name: &str) -> Option<Family> {
    match (vendor, product) {
        (Some(SONY), _) => return Some(Family::PlayStation),
        (Some(NINTENDO), _) => return Some(Family::Nintendo),
        (Some(VALVE), Some(STEAM_DECK)) => return Some(Family::SteamDeck),
        (Some(MICROSOFT), _) => return Some(Family::Xbox),
        _ => {}
    }
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["dualsense", "dualshock", "playstation", "ps3", "ps4", "ps5"]) {
        Some(Family::PlayStation)
    } else if has(&["pro controller", "joy-con", "joycon", "switch", "nintendo"]) {
        Some(Family::Nintendo)
    } else if has(&["steam deck"]) {
        Some(Family::SteamDeck)
    } else if has(&["xbox", "x-box"]) {
        Some(Family::Xbox)
    } else {
        None
    }
}

/// Whether a controller's Linux driver gives its buttons an Xbox
/// controller's codes: an Xbox controller (its maker, its name), or
/// Steam's virtual one (an Xbox 360 controller's, whatever's behind it).
pub fn xbox_codes(vendor: Option<u16>, product: Option<u16>, name: &str) -> bool {
    matches!((vendor, product), (Some(VALVE), Some(STEAM_VIRTUAL)))
        || name.to_lowercase().contains("steam virtual")
        || classify(vendor, product, name) == Some(Family::Xbox)
}

/// How a controller is read when gilrs has no layout of its own for it
/// (SDL's database doesn't have its model and firmware exactly): on Linux,
/// gilrs then goes by the driver's codes' names, and an Xbox controller
/// comes out with X and Y the other way round and its triggers as axes it
/// calls Z (on a newer firmware than the database knows, this is any Xbox
/// controller). Read as SDL's database lays such controllers out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unmapped {
    /// X and Y are each other's: the Linux drivers for Xbox controllers
    /// (xpad, xone, xpadneo, hid-microsoft) give X the code gilrs takes
    /// for the top button.
    pub swap_xy: bool,
    /// Where LT and RT are, when they're axes.
    pub triggers: Option<TriggerAxes>,
    /// The right stick is Z and RZ (an Xbox controller over Bluetooth).
    pub right_stick_z: bool,
}

/// The axes a controller's triggers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerAxes {
    /// Z and RZ (by USB or Microsoft's wireless adapter; its right stick
    /// being RX and RY).
    Z,
    /// The brake and the gas (over Bluetooth, its right stick being Z and
    /// RZ).
    BrakeGas,
}

impl Unmapped {
    /// A controller gilrs has no layout for: `xbox`, it says it's an Xbox
    /// controller (its maker, its name); and what gilrs found it has:
    /// triggers as buttons, a right stick (RX and RY), Z and RZ.
    pub fn of(xbox: bool, trigger_buttons: bool, right_stick: bool, z: bool) -> Self {
        let triggers = match (trigger_buttons, right_stick, z) {
            (true, _, _) => None,
            (false, true, true) => Some(TriggerAxes::Z),
            (false, false, _) => Some(TriggerAxes::BrakeGas),
            (false, true, false) => None,
        };
        Unmapped {
            swap_xy: xbox,
            triggers,
            right_stick_z: !right_stick && z,
        }
    }
}

/// A family from SDL's (and Steam's) controller type names ("ps5",
/// "xboxone", "switchpro").
pub fn from_type(kind: &str) -> Option<Family> {
    let k = kind.trim().to_lowercase();
    if k.starts_with("ps") {
        Some(Family::PlayStation)
    } else if k.contains("switch") || k.contains("joycon") || k.contains("gamecube") {
        Some(Family::Nintendo)
    } else if k.contains("deck") || k.contains("neptune") {
        Some(Family::SteamDeck)
    } else if k.contains("xbox") {
        Some(Family::Xbox)
    } else {
        None
    }
}

/// A controller behind Steam's virtual one, as Steam's file says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamPad {
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    pub kind: String,
    pub name: String,
}

/// Steam's virtual controllers (the file its `SteamVirtualGamepadInfo`
/// names), by slot: "[slot 0]", then "VID=0x054c", "PID=…", "type=ps5",
/// "name=…" lines.
pub fn steam_pads(text: &str) -> BTreeMap<u32, SteamPad> {
    let mut pads = BTreeMap::new();
    let mut slot: Option<u32> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(n) = line
            .strip_prefix("[slot ")
            .and_then(|r| r.strip_suffix(']'))
        {
            slot = n.trim().parse().ok();
            if let Some(s) = slot {
                pads.entry(s).or_insert_with(SteamPad::default);
            }
            continue;
        }
        let (Some(s), Some((key, value))) = (slot, line.split_once('=')) else {
            continue;
        };
        let pad = pads.entry(s).or_insert_with(SteamPad::default);
        match key.trim() {
            "VID" => pad.vendor = number(value),
            "PID" => pad.product = number(value),
            "type" => pad.kind = value.trim().to_owned(),
            "name" => pad.name = value.trim().to_owned(),
            _ => {}
        }
    }
    pads
}

/// "0x054c" or "1356".
fn number(s: &str) -> Option<u16> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u16::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// A Steam virtual controller's slot, from its name ("Steam Virtual
/// Gamepad 2", "… pad 2"), as SDL reads it.
pub fn steam_slot(name: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    let at = lower.find("pad ")? + 4;
    let digits: String = lower[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// What kind of controller a device is: what it says it is; or, for
/// Steam's virtual one, what Steam says is behind it (`steam_info`: its
/// file's text), or on a Steam Deck, the Deck's own controls.
pub fn family(
    vendor: Option<u16>,
    product: Option<u16>,
    name: &str,
    steam_info: Option<&str>,
    on_deck: bool,
) -> Family {
    let virtual_pad = matches!((vendor, product), (Some(VALVE), Some(STEAM_VIRTUAL)))
        || name.to_lowercase().contains("steam virtual");
    // (Steam's virtual controller as it once called itself: an Xbox 360's.)
    let maybe_virtual = matches!((vendor, product), (Some(MICROSOFT), Some(XBOX_360)));
    if (virtual_pad || maybe_virtual)
        && let Some(f) = steam_info.and_then(|text| behind_steam(text, name))
    {
        return f;
    }
    if virtual_pad {
        return if on_deck {
            Family::SteamDeck
        } else {
            Family::Xbox
        };
    }
    classify(vendor, product, name).unwrap_or(Family::Xbox)
}

/// The controller behind Steam's virtual one named `name`: its slot's, or
/// the only one there is.
fn behind_steam(text: &str, name: &str) -> Option<Family> {
    let pads = steam_pads(text);
    let pad = match steam_slot(name).and_then(|s| pads.get(&s)) {
        Some(p) => p,
        None if pads.len() == 1 => pads.values().next()?,
        None => return None,
    };
    classify(pad.vendor, pad.product, &pad.name).or_else(|| from_type(&pad.kind))
}

/// Whether this is a Steam Deck: Steam says so, or the machine's own
/// board name ("Jupiter", the first; "Galileo", the OLED one).
pub fn on_steam_deck() -> bool {
    if std::env::var("SteamDeck").is_ok_and(|v| v == "1") {
        return true;
    }
    std::fs::read_to_string("/sys/devices/virtual/dmi/id/board_name")
        .is_ok_and(|b| matches!(b.trim(), "Jupiter" | "Galileo"))
}

/// Whether this is SteamOS (a Steam Deck's, another handheld's, a PC's):
/// its os-release says so.
pub fn on_steamos() -> bool {
    std::fs::read_to_string("/etc/os-release").is_ok_and(|t| is_steamos(&t))
}

/// An os-release's text says it's SteamOS (or a system built on it).
fn is_steamos(os_release: &str) -> bool {
    os_release.lines().any(|l| {
        let (key, value) = l.trim().split_once('=').unwrap_or_default();
        let value = value.trim_matches('"');
        (key == "ID" && value == "steamos")
            || (key == "ID_LIKE" && value.split_whitespace().any(|w| w == "steamos"))
    })
}

/// Whether there's a Game Mode here (a Steam Deck, SteamOS, or Steam's
/// own controller UI running the session): Steam reads its list of games
/// again on going back to it.
pub fn has_game_mode() -> bool {
    on_steam_deck() || on_steamos() || from_steam_gamepad_ui()
}

/// Whether Steam started the app from its controller UI (Big Picture, a
/// Steam Deck's Game Mode): the controller UI's up from the start.
pub fn from_steam_gamepad_ui() -> bool {
    std::env::var("SteamGamepadUI").is_ok_and(|v| !v.is_empty() && v != "0")
        || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.eq_ignore_ascii_case("gamescope"))
}

/// The controllers SDL is told to leave alone (Steam does, for the real
/// ones behind its virtual ones): "0x28de/0x1205,0x054c/0x0ce6".
pub fn sdl_devices(list: &str) -> Vec<(u16, u16)> {
    list.split(',')
        .filter_map(|d| {
            let (v, p) = d.split_once('/')?;
            Some((number(v)?, number(p)?))
        })
        .collect()
}

/// Whether a controller is to be left alone, as SDL's
/// `SDL_GAMECONTROLLER_IGNORE_DEVICES` (and `…_EXCEPT`) say.
pub fn ignored(
    vendor: Option<u16>,
    product: Option<u16>,
    ignore: &[(u16, u16)],
    only: Option<&[(u16, u16)]>,
) -> bool {
    let (Some(v), Some(p)) = (vendor, product) else {
        return false;
    };
    if let Some(only) = only
        && !only.contains(&(v, p))
    {
        return true;
    }
    ignore.contains(&(v, p))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SteamOS by its os-release: its own, or one built on it; others not.
    #[test]
    fn steamos_by_its_os_release() {
        assert!(is_steamos("NAME=\"SteamOS\"\nID=steamos\nID_LIKE=arch\n"));
        assert!(is_steamos("ID=\"holo\"\nID_LIKE=\"steamos arch\"\n"));
        assert!(!is_steamos("ID=ubuntu\nID_LIKE=debian\n"));
        assert!(!is_steamos("ID=steamosish\n"));
        assert!(!is_steamos(""));
    }

    #[test]
    fn makers_and_names_say_the_family() {
        assert_eq!(
            classify(Some(SONY), Some(0x0ce6), "Wireless Controller"),
            Some(Family::PlayStation)
        );
        assert_eq!(
            classify(Some(NINTENDO), Some(0x2009), "Pro Controller"),
            Some(Family::Nintendo)
        );
        assert_eq!(
            classify(Some(VALVE), Some(STEAM_DECK), "Steam Deck"),
            Some(Family::SteamDeck)
        );
        assert_eq!(
            classify(Some(MICROSOFT), Some(0x0b12), "Xbox Wireless Controller"),
            Some(Family::Xbox)
        );
        // No maker to go by (Bluetooth, some drivers): the name.
        assert_eq!(
            classify(None, None, "DualSense Wireless Controller"),
            Some(Family::PlayStation)
        );
        assert_eq!(
            classify(None, None, "Nintendo Switch Pro Controller"),
            Some(Family::Nintendo)
        );
        assert_eq!(classify(Some(0x2dc8), Some(0x3106), "8BitDo Pro 2"), None);
        assert_eq!(
            family(Some(0x2dc8), Some(0x3106), "8BitDo Pro 2", None, false),
            Family::Xbox
        );
    }

    /// Steam's file, as SDL reads it.
    const STEAM_INFO: &str = "[slot 0]\nhandle=0x1234\nVID=0x28de\nPID=0x1205\ntype=xbox360\n\
                              name=Steam Deck\n\n[slot 1]\nhandle=99\nVID=0x054c\nPID=0x0ce6\n\
                              type=ps5\nname=DualSense Wireless Controller\n";

    #[test]
    fn reads_steams_virtual_controllers() {
        let pads = steam_pads(STEAM_INFO);
        assert_eq!(pads.len(), 2);
        assert_eq!(pads[&0].vendor, Some(VALVE));
        assert_eq!(pads[&0].product, Some(STEAM_DECK));
        assert_eq!(pads[&1].kind, "ps5");
        assert_eq!(pads[&1].name, "DualSense Wireless Controller");
        assert_eq!(steam_slot("Steam Virtual Gamepad 1"), Some(1));
        assert_eq!(steam_slot("Microsoft X-Box 360 pad 0"), Some(0));
        assert_eq!(steam_slot("Xbox Wireless Controller"), None);
        // Decimal numbers too.
        assert_eq!(steam_pads("[slot 3]\nVID=1356\n")[&3].vendor, Some(SONY));
    }

    #[test]
    fn sees_through_steams_virtual_controller() {
        let v = (Some(VALVE), Some(STEAM_VIRTUAL));
        // The Deck's own controls in slot 0, a DualSense in slot 1.
        let deck = family(v.0, v.1, "Steam Virtual Gamepad 0", Some(STEAM_INFO), true);
        let ds = family(v.0, v.1, "Steam Virtual Gamepad 1", Some(STEAM_INFO), true);
        assert_eq!((deck, ds), (Family::SteamDeck, Family::PlayStation));
        // Only a type to go by.
        let only = "[slot 0]\ntype=switchpro\n";
        assert_eq!(
            family(v.0, v.1, "Steam Virtual Gamepad 0", Some(only), false),
            Family::Nintendo
        );
        // Without Steam's file: a Deck's own, on a Deck; else as it looks.
        assert_eq!(
            family(v.0, v.1, "Steam Virtual Gamepad 0", None, true),
            Family::SteamDeck
        );
        assert_eq!(
            family(v.0, v.1, "Steam Virtual Gamepad 0", None, false),
            Family::Xbox
        );
        // An Xbox 360 pad that's Steam's, named as it once was.
        assert_eq!(
            family(
                Some(MICROSOFT),
                Some(XBOX_360),
                "Microsoft X-Box 360 pad 1",
                Some(STEAM_INFO),
                false
            ),
            Family::PlayStation
        );
        // A real Xbox 360 pad, no Steam: an Xbox's.
        assert_eq!(
            family(
                Some(MICROSOFT),
                Some(XBOX_360),
                "Microsoft X-Box 360 pad",
                None,
                false
            ),
            Family::Xbox
        );
    }

    #[test]
    fn types_name_families() {
        assert_eq!(from_type("ps4"), Some(Family::PlayStation));
        assert_eq!(from_type("PS5"), Some(Family::PlayStation));
        assert_eq!(from_type("xboxone"), Some(Family::Xbox));
        assert_eq!(from_type("joyconpair"), Some(Family::Nintendo));
        assert_eq!(from_type("unknown"), None);
    }

    #[test]
    fn devices_left_alone() {
        let list = sdl_devices("0x28de/0x1205,0x054c/0x0ce6, junk");
        assert_eq!(list, vec![(VALVE, STEAM_DECK), (SONY, 0x0ce6)]);
        assert!(ignored(Some(VALVE), Some(STEAM_DECK), &list, None));
        assert!(!ignored(Some(VALVE), Some(STEAM_VIRTUAL), &list, None));
        let only = [(VALVE, STEAM_VIRTUAL)];
        assert!(ignored(Some(SONY), Some(1), &[], Some(&only)));
        assert!(!ignored(Some(VALVE), Some(STEAM_VIRTUAL), &[], Some(&only)));
        // Nothing to go by: kept.
        assert!(!ignored(None, None, &list, Some(&only)));
    }

    /// Controllers gilrs has no layout for, read as SDL's database lays
    /// them out.
    #[test]
    fn controllers_without_a_layout() {
        // An Xbox controller by USB or the wireless adapter (xpad, xone):
        // triggers on Z and RZ, the right stick on RX and RY; X and Y
        // swapped.
        assert_eq!(
            Unmapped::of(true, false, true, true),
            Unmapped {
                swap_xy: true,
                triggers: Some(TriggerAxes::Z),
                right_stick_z: false
            }
        );
        // Over Bluetooth (hid-microsoft): the right stick on Z and RZ, the
        // triggers the brake and gas.
        assert_eq!(
            Unmapped::of(true, false, false, true),
            Unmapped {
                swap_xy: true,
                triggers: Some(TriggerAxes::BrakeGas),
                right_stick_z: true
            }
        );
        // Triggers that are buttons already (a PlayStation controller's
        // L2 and R2): left as they are, and so are its buttons.
        assert_eq!(
            Unmapped::of(false, true, true, true),
            Unmapped {
                swap_xy: false,
                triggers: None,
                right_stick_z: false
            }
        );
        // A pad with no Z: no triggers made up.
        assert_eq!(Unmapped::of(false, false, true, false).triggers, None);
        // Whose codes are an Xbox controller's: its maker's or its name
        // says so, or it's Steam's; not a pad nothing's known of.
        assert!(xbox_codes(Some(MICROSOFT), Some(0x0b12), "Controller"));
        assert!(xbox_codes(
            Some(0x20d6),
            Some(1),
            "Xbox Series X Controller"
        ));
        assert!(xbox_codes(
            Some(VALVE),
            Some(STEAM_VIRTUAL),
            "Steam Virtual Gamepad"
        ));
        assert!(!xbox_codes(Some(SONY), Some(0x0ce6), "Wireless Controller"));
        assert!(!xbox_codes(
            Some(0x0079),
            Some(0x0006),
            "Generic USB Joystick"
        ));
    }

    #[test]
    fn old_settings_read_as_the_usual() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        let s: Settings =
            serde_json::from_str(r#"{"mode":"Always","labels":"PlayStation"}"#).unwrap();
        assert_eq!(s.mode, Mode::Always);
        assert_eq!(s.labels, Some(Family::PlayStation));
        assert_eq!(s.size, 115);
    }
}
