package app.ichioshi

import org.json.JSONObject

/** How a theme's buttons are cut. */
enum class Corners { ROUND, SOFT, SQUARE, CUT, PETAL }

/** What they're made of. */
enum class Finish {
  FLAT,
  /** Puffed up: lit from above, shaded below. */
  PUFFY,
  /** A key on a stereo. */
  KEY,
  /** A neon tube bent around it. */
  TUBE,
  /** A darker edge under it. */
  LEDGE,
  /** A hard shadow beside it. */
  SHADOWED,
}

/** How the timeline shows how far the episode is. */
enum class Groove { ROUND, SQUARE, BLOCKS, FRAMED, TUBE, PUFFY }

/** Where it is. */
enum class Knob { DOT, RINGED, TICK, BLOCK, DIAMOND, FADER, BLOSSOM, LANTERN }

/**
 * A theme's letters and shapes in the player, after what it does to the
 * app's pages (mobile/src/themes.css; the desktop player's are in
 * src/app/gui/player_skin.rs).
 */
class Style(
  /** Its fonts (assets/fonts/themes): medium, semi-bold, bold, and titles'. */
  val medium: String,
  val semibold: String,
  val bold: String,
  val display: String,
  /** How big its letters are set, against Inter's; and a title (sp). */
  val scale: Float = 1f,
  val title: Float = 17f,
  val corners: Corners = Corners.ROUND,
  /** How round what's rounded in Studio is, against it. */
  val round: Float = 1f,
  val finish: Finish = Finish.FLAT,
  val track: Groove = Groove.ROUND,
  /** The timeline's height (dp), and a block's width and the gap after it. */
  val thick: Float = 4f,
  val block: Float = 5f,
  val gap: Float = 2f,
  val knob: Knob = Knob.DOT,
  /** The line around its buttons over the picture (dp). */
  val edge: Float = 1f,
)

/** Every theme's but Studio's, which is the player as it's always been. */
val STYLES: Map<String, Style> = mapOf(
  "glass" to Style("Figtree-500", "Figtree-600", "Figtree-700", "Figtree-700", 1.04f, 17f, round = 1.6f, thick = 5f),
  "theatre" to Style("Jost-500", "Jost-600", "Jost-600", "PlayfairDisplay-700", 1.06f, 18f, round = 0.4f,
    knob = Knob.DIAMOND),
  "billboard" to Style("Archivo-500", "Archivo-600", "Archivo-600", "ArchivoNarrow-700", 1f, 20f, round = 0.6f,
    track = Groove.SQUARE),
  "lights" to Style("HankenGrotesk-400", "HankenGrotesk-500", "HankenGrotesk-500", "HankenGrotesk-300", 1.06f, 20f,
    Corners.SQUARE, 0f, track = Groove.SQUARE, thick = 2f, knob = Knob.TICK),
  "neon" to Style("Quicksand-600", "Quicksand-700", "Quicksand-700", "TiltNeon-400", 1.02f, 19f, round = 1.2f,
    finish = Finish.TUBE, track = Groove.TUBE),
  "terminal" to Style("JetBrainsMono-500", "JetBrainsMono-700", "JetBrainsMono-700", "JetBrainsMono-700", 0.92f, 15f,
    Corners.SQUARE, 0f, track = Groove.BLOCKS, thick = 9f, block = 5f, gap = 2f, knob = Knob.BLOCK),
  "sumi" to Style("ZenKakuGothicNew-500", "ZenKakuGothicNew-700", "ZenKakuGothicNew-700", "ShipporiMincho-800", 1.04f, 19f,
    Corners.SOFT, 0.2f, track = Groove.SQUARE, thick = 3f, knob = Knob.BLOCK),
  "manga" to Style("ZenKakuGothicNew-700", "ZenKakuGothicNew-700", "ZenKakuGothicNew-900", "DelaGothicOne-400", 1.04f, 16f,
    Corners.SQUARE, 0f, Finish.SHADOWED, Groove.SQUARE, 6f, knob = Knob.BLOCK, edge = 2f),
  "cockpit" to Style("ChakraPetch-500", "ChakraPetch-600", "ChakraPetch-700", "ChakraPetch-600", 1.02f, 18f,
    Corners.CUT, 0f, track = Groove.BLOCKS, thick = 6f, block = 6f, gap = 3f, knob = Knob.TICK),
  "quest" to Style("DotGothic16-400", "DotGothic16-400", "DotGothic16-400", "PixelifySans-600", 1.1f, 20f,
    Corners.SQUARE, 0f, Finish.LEDGE, Groove.FRAMED, 11f, knob = Knob.BLOCK, edge = 2f),
  "aurora" to Style("Outfit-400", "Outfit-500", "Outfit-600", "Outfit-400", 1.06f, 18f, round = 1.8f, thick = 5f),
  "study" to Style("AlegreyaSans-500", "AlegreyaSans-700", "AlegreyaSans-700", "CormorantGaramond-700", 1.14f, 22f,
    round = 0.5f, knob = Knob.RINGED),
  "hifi" to Style("Saira-500", "Saira-500", "Saira-600", "Saira-500", 1.02f, 17f, Corners.SOFT, 0.7f, Finish.KEY,
    Groove.BLOCKS, 8f, 4f, 2f, Knob.FADER),
  "vhs" to Style("ArchivoNarrow-500", "ArchivoNarrow-600", "ArchivoNarrow-700", "VT323-400", 1.1f, 24f,
    Corners.SOFT, 0.3f, track = Groove.SQUARE, knob = Knob.TICK),
  "mochi" to Style("Baloo2-600", "Baloo2-700", "Baloo2-800", "Baloo2-800", 1.08f, 18f, round = 1.9f,
    finish = Finish.PUFFY, track = Groove.PUFFY, thick = 8f),
  "poster" to Style("Archivo-500", "Archivo-600", "Archivo-800", "Anton-400", 1f, 19f, Corners.SQUARE, 0f,
    track = Groove.SQUARE, thick = 8f, knob = Knob.BLOCK, edge = 2f),
  "magazine" to Style("InstrumentSans-500", "InstrumentSans-500", "InstrumentSans-600", "InstrumentSerif-400", 1f, 23f,
    round = 0f, track = Groove.SQUARE, thick = 2f),
  "console" to Style("MPLUSRounded1c-500", "MPLUSRounded1c-700", "MPLUSRounded1c-800", "MPLUSRounded1c-800", 1f, 17f,
    round = 1.4f, thick = 5f, knob = Knob.RINGED, edge = 0f),
  "sakura" to Style("ZenMaruGothic-500", "ZenMaruGothic-700", "ZenMaruGothic-700", "KaiseiDecol-700", 1.03f, 18f,
    Corners.PETAL, 1.5f, knob = Knob.BLOSSOM),
  "festival" to Style("ZenKakuGothicNew-700", "ZenKakuGothicNew-700", "ZenKakuGothicNew-900", "YujiSyuku-400", 1.04f, 20f,
    round = 0.7f, knob = Knob.LANTERN),
)

/** "#rrggbbaa", as Android has colors; null if it isn't one. */
fun rgba(s: String): Int? {
  if (s.length != 9 || s[0] != '#') return null
  val v = s.substring(1).toLongOrNull(16) ?: return null
  return ((v ushr 8) or ((v and 0xff) shl 24)).toInt()
}

/** [c] at [alpha] (0 to 1). */
fun Int.at(alpha: Float): Int = (this and 0xFFFFFF) or (Math.round(alpha * 255) shl 24)

/** [c] over [under], solid. */
fun Int.over(under: Int): Int {
  val a = this ushr 24
  fun part(shift: Int) = ((this ushr shift and 0xff) * a + (under ushr shift and 0xff) * (255 - a) + 127) / 255
  return (0xff shl 24) or (part(16) shl 16) or (part(8) shl 8) or part(0)
}

/**
 * The theme the player wears: the app's, sent with what to play (its key
 * and colors: Look::css in src/look.rs). Studio, or one this player
 * doesn't know: [style] null, and everything as it's always been.
 */
class PlayerTheme private constructor(val key: String, val style: Style?, vars: Map<String, Int>) {
  // Studio's (mobile/src/app.css), then the theme's in their place.
  private val color: (String, Int) -> Int = { name, studio -> vars["--$name"] ?: studio }

  /** Text and icons over the picture; secondary there. */
  val bright = if (style == null) Colors.WHITE else color("text", Colors.WHITE)
  val dim = if (style == null) Colors.DIM else bright.at(0.82f)
  /** What stands out (checks, the open tool, actions in messages), its gradient's end, and what's written on it. */
  val accent = color("accent", 0xFF8B7CFF.toInt())
  val accent2 = color("accent2", 0xFF5B8CFF.toInt())
  val onAccent = color("on-accent", Colors.WHITE)
  /** The timeline, played; openings and endings on it. */
  val played = color("played", accent)
  val marked = color("marked", 0xFFFFC45C.toInt())
  /** The chosen track row; the open tool's circle. */
  val accent10 = accent.at(0.1f)
  val accent16 = accent.at(0.16f)
  /**
   * The party chip: the accent at 18% over black, 85% opaque, so its text
   * stays readable on a bright frame; and its text.
   */
  val chip = if (style == null) 0xD919162E.toInt() else accent.at(0.18f).over(Colors.BLACK).at(0.85f)
  val chipText = if (style == null) 0xFFC9C2FF.toInt() else Colors.WHITE.at(0.45f).over(accent)
  /** The panel and the error card (a little see-through); without that. */
  val solid = color("player", 0xFF171B24.toInt())
  val surface = solid.at(0.96f)
  /** Stepper buttons, the secondary button; the message pill, the scrub bubble. */
  // (The study's are leather too: its pages' green doesn't go with it.)
  val surface2 = if (key == "study") 0xFF572A1D.toInt() else color("surface2", 0xFF1F2430.toInt()).over(solid)
  val floating = (if (style == null || key == "study") surface2 else color("raised", surface2)).at(0.94f)
  /** Borders. */
  val line = color("line", 0xFF272D3B.toInt()).over(solid)
  /** On surfaces: text, secondary text, headings and notes. */
  val text = color("text", 0xFFE9ECF3.toInt())
  val muted = color("muted", 0xFF8B94A8.toInt())
  val faint = color("faint", 0xFF5A6274.toInt())
  /** The error icon. */
  val red = color("red", 0xFFF87171.toInt())
  /** What captions on the bare picture are on. */
  val caption = if (style == null) Colors.CAPTION else solid.at(0.72f)
  /** Its play button isn't filled: a line around the picture's middle. */
  val hollow = key == "lights" || key == "neon"
  /** What's written on the button to press in a card (the neon one's isn't filled). */
  val primaryInk = if (key == "neon") bright else onAccent
  /** The line around buttons over the picture; the moment button's, and how thick it is (dp). */
  val edging = when (key) {
    "studio" -> Colors.GLASS_RING
    "neon" -> played
    "theatre", "terminal", "cockpit", "study", "sakura", "festival", "vhs", "sumi" -> accent
    "hifi", "mochi", "console" -> Colors.TRANSPARENT
    else -> bright
  }
  val momentLine = when (key) {
    "manga" -> 3f
    "quest", "poster", "cockpit" -> 2f
    "lights", "terminal" -> 1f
    else -> 1.5f
  }

  /** How round what's rounded by [dp] in Studio is. */
  fun radius(dp: Float) = if (style == null) dp else dp * style.round

  /** What a remote is on: the ring around it. */
  val mark = when (key) {
    "studio", "console", "manga", "quest", "poster" -> accent
    else -> Colors.WHITE
  }

  companion object {
    val STUDIO = PlayerTheme("studio", null, mapOf())

    /** From what the core sent ({"key", "vars"}). */
    fun from(json: String?): PlayerTheme {
      val o = runCatching { JSONObject(json ?: "") }.getOrNull() ?: return STUDIO
      val key = o.optString("key")
      val style = STYLES[key] ?: return STUDIO
      val vars = o.optJSONObject("vars") ?: return STUDIO
      return PlayerTheme(key, style, vars.keys().asSequence().mapNotNull { k -> rgba(vars.optString(k))?.let { k to it } }.toMap())
    }
  }
}
