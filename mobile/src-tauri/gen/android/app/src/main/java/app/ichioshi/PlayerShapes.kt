package app.ichioshi

import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.drawable.Drawable
import kotlin.math.max
import kotlin.math.min

// What the themes draw the player with (Studio's is made of Android's own
// ovals and rounded boxes: PlayerStyle.kt).

/** The player's round controls: what each is for, for the theme to draw. */
enum class Disc { BACK, TOOL, SEEK, PLAY, ASK, STEP, BUSY }

/** [r] cut the theme's way: a disc, a pill, or a box as round as [radius] (dp, in Studio). */
private fun Path.outline(kit: Kit, r: RectF, radius: Float?, pill: Boolean) {
  reset()
  val style = kit.theme.style ?: return
  val half = min(r.width(), r.height()) / 2
  val whole = radius == null || pill
  when (style.corners) {
    Corners.CUT -> {
      val by = min(if (radius == null) half * 0.44f else half * 0.5f, kit.dp(14))
      moveTo(r.left + by, r.top)
      lineTo(r.right, r.top)
      lineTo(r.right, r.bottom - by)
      lineTo(r.right - by, r.bottom)
      lineTo(r.left, r.bottom)
      lineTo(r.left, r.top + by)
      close()
    }
    Corners.PETAL -> {
      val big = if (whole) half * 0.94f else min(kit.dp(radius!! * style.round), half)
      val small = if (whole) half * 0.24f else big * 0.3f
      addRoundRect(r, floatArrayOf(big, big, small, small, big, big, small, small), Path.Direction.CW)
    }
    else -> {
      val by = when {
        !whole -> kit.dp(radius!! * style.round)
        style.corners == Corners.ROUND -> half
        style.corners == Corners.SOFT -> kit.dp(12f * max(style.round, 0.3f))
        else -> 0f
      }
      val c = min(by, half)
      addRoundRect(r, c, c, Path.Direction.CW)
    }
  }
}

/**
 * A button, a pill or a small box of the theme's: filled ([fill] to
 * [fill2]), lined, and finished its way when it's [loud] (the main thing to
 * press) or when everything in the theme is.
 */
class Plate(
  private val kit: Kit,
  private val radius: Float?,
  private val fill: ColorStateList,
  private val fill2: Int = fill.defaultColor,
  private val lineDp: Float = 0f,
  private val line: Int = 0,
  private val loud: Boolean = false,
  private val pill: Boolean = false,
  /** Only the shape itself: a ripple's mask, a countdown's fill. */
  private val bare: Boolean = false,
) : Drawable() {
  constructor(kit: Kit, radius: Float?, fill: Int, fill2: Int = fill, lineDp: Float = 0f, line: Int = 0, loud: Boolean = false,
    pill: Boolean = false, bare: Boolean = false) :
    this(kit, radius, ColorStateList.valueOf(fill), fill2, lineDp, line, loud, pill, bare)

  /** Its panel's open. */
  var on = false
    set(v) {
      if (field != v) {
        field = v
        invalidateSelf()
      }
    }
  /** It's drawn (a track's, only when it's chosen). */
  var shown = true
    set(v) {
      if (field != v) {
        field = v
        invalidateSelf()
      }
    }
  private val style = kit.theme.style
  private val finish = if (bare) Finish.FLAT else style?.finish ?: Finish.FLAT
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val path = Path()
  private val inner = Path()
  private val box = RectF()
  private var pressed = false

  override fun onBoundsChange(b: android.graphics.Rect) {
    box.set(b)
    path.outline(kit, box, radius, pill)
    val w = kit.dp(lineDp) / 2
    val r = RectF(box)
    r.inset(w, w)
    inner.outline(kit, r, radius, pill)
  }

  override fun isStateful() = fill.isStateful || finish == Finish.KEY

  override fun onStateChange(state: IntArray): Boolean {
    val p = android.R.attr.state_pressed in state
    if (p == pressed) return false
    pressed = p
    invalidateSelf()
    return true
  }

  private fun down(top: Int, bottom: Int, sideways: Boolean = false): Shader = if (sideways) {
    LinearGradient(box.left, 0f, box.right, 0f, top, bottom, Shader.TileMode.CLAMP)
  } else {
    LinearGradient(0f, box.top, 0f, box.bottom, top, bottom, Shader.TileMode.CLAMP)
  }

  private fun fill(c: Canvas, color: Int, dx: Float = 0f, dy: Float = 0f) {
    if (color ushr 24 == 0) return
    paint.shader = null
    paint.style = Paint.Style.FILL
    paint.color = color
    c.save()
    c.translate(dx, dy)
    c.drawPath(path, paint)
    c.restore()
  }

  private fun shade(c: Canvas, s: Shader) {
    paint.style = Paint.Style.FILL
    paint.color = Colors.BLACK
    paint.shader = s
    c.drawPath(path, paint)
    paint.shader = null
  }

  override fun draw(c: Canvas) {
    if (!shown) return
    val main = if (on) kit.theme.accent16 else fill.getColorForState(state, fill.defaultColor)
    val seen = main ushr 24 != 0
    when {
      finish == Finish.KEY && (seen || on) -> {
        if (on || pressed) {
          fill(c, 0xFF0C0D0E.toInt())
          shade(c, down(0xFF141516.toInt(), 0xFF2A2C2E.toInt()))
        } else {
          fill(c, 0x8A000000.toInt(), 0f, kit.dp(2))
          fill(c, 0xFF62666A.toInt())
          c.save()
          c.clipPath(path)
          c.translate(0f, kit.dp(1))
          if (loud) shade(c, down(kit.theme.accent, kit.theme.accent2)) else shade(c, down(0xFF3B3E41.toInt(), 0xFF26282A.toInt()))
          c.restore()
        }
        return
      }
      finish == Finish.PUFFY && seen -> {
        fill(c, 0x59100519, 0f, kit.dp(2.5f))
        fill(c, main)
        shade(c, LinearGradient(0f, box.top, 0f, box.bottom,
          intArrayOf(0x4DFFFFFF, 0x08FFFFFF, 0x00140622, 0x57140622), floatArrayOf(0f, 0.2f, 0.7f, 1f), Shader.TileMode.CLAMP))
        return
      }
      finish == Finish.LEDGE && loud -> fill(c, 0xFFA87A10.toInt(), 0f, kit.dp(3))
      finish == Finish.SHADOWED && seen && loud -> fill(c, 0xFF4A4A4A.toInt(), kit.dp(3), kit.dp(3))
    }
    if (main == fill.defaultColor && fill2 != main) {
      shade(c, down(main, fill2, sideways = kit.theme.key == "aurora" || kit.theme.key == "sakura"))
    } else {
      fill(c, main)
    }
    if (lineDp > 0 && line ushr 24 != 0) {
      paint.shader = null
      paint.style = Paint.Style.STROKE
      if (finish == Finish.TUBE && lineDp >= 1.5f) {
        for ((w, a) in listOf(9f to 0.14f, 6f to 0.22f, 4f to 0.4f)) {
          paint.strokeWidth = kit.dp(w)
          paint.color = line.at(a)
          c.drawPath(inner, paint)
        }
        paint.strokeWidth = kit.dp(lineDp)
        paint.color = Colors.WHITE.at(0.78f).over(line)
      } else {
        paint.strokeWidth = max(1f, kit.dp(lineDp))
        paint.color = line
      }
      c.drawPath(inner, paint)
    }
  }

  override fun setAlpha(alpha: Int) {}
  override fun setColorFilter(f: ColorFilter?) {}

  @Deprecated("Deprecated in Java")
  override fun getOpacity() = PixelFormat.TRANSLUCENT
}

/** The theme's round controls. */
fun Kit.themed(kind: Disc): Drawable {
  val t = theme
  val s = t.style!!
  // (Seen through where the theme's flat; whole where it's made of something.)
  val whole = s.finish == Finish.KEY || s.finish == Finish.PUFFY
  val glass = if (whole) t.surface2 else t.solid.at(if (s.edge > 1f) 0.86f else 0.62f)
  return when (kind) {
    Disc.TOOL -> Plate(this, null, Colors.TRANSPARENT)
    Disc.BACK -> when {
      whole -> Plate(this, null, t.surface2)
      s.edge > 1f -> Plate(this, null, glass, lineDp = s.edge, line = t.edging)
      else -> Plate(this, null, t.bright.at(0.14f))
    }
    Disc.SEEK, Disc.BUSY -> Plate(this, null, glass, lineDp = s.edge, line = if (s.edge > 1f) t.edging else t.edging.at(0.55f * (t.edging ushr 24) / 255f))
    Disc.ASK -> Plate(this, null, glass, lineDp = max(1.5f, s.edge), line = if (whole) t.accent else t.edging)
    Disc.PLAY -> when (t.key) {
      "lights" -> Plate(this, null, t.solid.at(0.55f), lineDp = 1f, line = t.bright)
      "neon" -> Plate(this, null, t.solid.at(0.78f), lineDp = 2.5f, line = t.accent)
      "manga", "quest", "poster" -> Plate(this, null, t.accent, t.accent2, if (t.key == "manga") 3f else 0f, Colors.BLACK, loud = true)
      else -> Plate(this, null, t.accent, t.accent2, loud = true)
    }
    Disc.STEP -> Plate(this, null, t.surface2, lineDp = if (whole) 0f else 1f, line = t.line)
  }
}

/** An error card's buttons, the theme's. */
fun Kit.themedButton(primary: Boolean): Drawable {
  val t = theme
  return when {
    primary && t.key == "neon" -> Plate(this, 10f, t.solid, lineDp = 2f, line = t.accent)
    primary -> Plate(this, 10f, t.accent, t.accent2, loud = true)
    else -> Plate(this, 10f, t.surface2, lineDp = if (t.edging == Colors.TRANSPARENT) 0f else t.style!!.edge, line = t.line)
  }
}

/**
 * What a remote or a keyboard is on: a bright ring with a dark one inside
 * it, so it shows on anything. Round a disc ([radius] null), it goes
 * outside; on a box, along its edge.
 */
class Ring(private val kit: Kit, private val radius: Float?) : Drawable() {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
  private val bright = Path()
  private val dark = Path()

  override fun onBoundsChange(b: android.graphics.Rect) {
    val out = if (radius == null) kit.dp(2.5f) else -kit.dp(1.25f)
    val r = RectF(b)
    r.inset(-out, -out)
    bright.outline(kit, r, radius, false)
    r.inset(kit.dp(2.25f), kit.dp(2.25f))
    dark.outline(kit, r, radius, false)
  }

  override fun draw(c: Canvas) {
    paint.strokeWidth = kit.dp(2)
    paint.color = 0xD9000000.toInt()
    c.drawPath(dark, paint)
    paint.strokeWidth = kit.dp(2.5f)
    paint.color = kit.theme.mark
    c.drawPath(bright, paint)
  }

  override fun setAlpha(alpha: Int) {}
  override fun setColorFilter(f: ColorFilter?) {}

  @Deprecated("Deprecated in Java")
  override fun getOpacity() = PixelFormat.TRANSLUCENT
}

/**
 * What the theme's panel, card, message and bubble are on: [radius] as in
 * Studio (dp); [big]: with the theme's frame.
 */
class Board(private val kit: Kit, private val radius: Float, private val fill: Int, private val big: Boolean) : Drawable() {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val path = Path()
  private val box = RectF()
  private val t = kit.theme

  override fun onBoundsChange(b: android.graphics.Rect) {
    box.set(b)
    path.outline(kit, box, radius, false)
  }

  private fun line(c: Canvas, widthDp: Float, color: Int, insetDp: Float = 0f) {
    val r = RectF(box)
    val by = kit.dp(insetDp + widthDp / 2)
    r.inset(by, by)
    val p = Path().apply { outline(kit, r, max(0f, radius - insetDp), false) }
    paint.shader = null
    paint.style = Paint.Style.STROKE
    paint.strokeWidth = kit.dp(widthDp)
    paint.color = color
    c.drawPath(p, paint)
  }

  private fun fill(c: Canvas, color: Int, s: Shader? = null) {
    paint.style = Paint.Style.FILL
    paint.color = if (s == null) color else Colors.BLACK
    paint.shader = s
    c.drawPath(path, paint)
    paint.shader = null
  }

  /** A band along the top, [h] dp high, inside the shape. */
  private fun top(c: Canvas, h: Float, colors: IntArray, sideways: Boolean = false, steps: Boolean = false) {
    c.save()
    c.clipPath(path)
    paint.style = Paint.Style.FILL
    if (steps) {
      val each = box.width() / colors.size
      for ((i, color) in colors.withIndex()) {
        paint.color = color
        c.drawRect(box.left + each * i, box.top, box.left + each * (i + 1), box.top + kit.dp(h), paint)
      }
    } else if (colors.size == 1) {
      paint.color = colors[0]
      c.drawRect(box.left, box.top, box.right, box.top + kit.dp(h), paint)
    } else {
      paint.color = Colors.BLACK
      paint.shader = if (sideways) LinearGradient(box.left, 0f, box.right, 0f, colors, null, Shader.TileMode.CLAMP)
      else LinearGradient(0f, box.top, 0f, box.top + kit.dp(h), colors, null, Shader.TileMode.CLAMP)
      c.drawRect(box.left, box.top, box.right, box.top + kit.dp(h), paint)
      paint.shader = null
    }
    c.restore()
  }

  private fun slope(vararg colors: Int, sideways: Boolean = false): Shader =
    if (sideways) LinearGradient(box.left, 0f, box.right, 0f, colors, null, Shader.TileMode.CLAMP)
    else LinearGradient(0f, box.top, 0f, box.bottom, colors, null, Shader.TileMode.CLAMP)

  override fun draw(c: Canvas) {
    val a = (fill ushr 24) / 255f
    when (t.key) {
      "glass" -> {
        fill(c, fill)
        fill(c, 0, LinearGradient(box.left, box.top, box.right, box.bottom, intArrayOf(0x2EFFFFFF, 0x0DFFFFFF, 0x17FFFFFF), null, Shader.TileMode.CLAMP))
        line(c, 1f, 0x47FFFFFF)
      }
      "theatre" -> {
        fill(c, fill)
        line(c, 1.5f, 0xFFC9973F.toInt())
        if (big) line(c, 1f, 0x66C9973F, 4f)
      }
      "billboard", "console" -> fill(c, fill)
      "lights" -> {
        fill(c, fill)
        line(c, 1f, 0xFF3A3A3A.toInt())
      }
      "neon" -> {
        fill(c, fill)
        if (big) {
          line(c, 4f, t.played.at(0.16f))
          line(c, 2.5f, t.played.at(0.3f), 0.5f)
        }
        line(c, 1.5f, Colors.WHITE.at(0.5f).over(t.played), 0.75f)
      }
      "sumi" -> {
        fill(c, fill)
        top(c, 2.5f, intArrayOf(t.accent))
      }
      "manga" -> {
        if (!big) {
          c.save()
          c.translate(kit.dp(3), kit.dp(3))
          fill(c, 0xFF4A4A4A.toInt())
          c.restore()
        }
        fill(c, fill)
        line(c, 2.5f, Colors.WHITE)
      }
      "cockpit" -> {
        fill(c, fill)
        line(c, 1.25f, t.played.at(0.7f))
      }
      "quest" -> {
        // A window in an old game: a white line inside a dark one.
        fill(c, 0xFF0A0C24.toInt())
        c.save()
        c.clipRect(box.left + kit.dp(2), box.top + kit.dp(2), box.right - kit.dp(2), box.bottom - kit.dp(2))
        fill(c, 0, slope(0xFF2B3CAB.toInt(), 0xFF131A5C.toInt()))
        c.restore()
        line(c, 2f, Colors.WHITE, 2f)
      }
      "aurora" -> {
        fill(c, 0, slope(0xFF0B1C3B.toInt().at(a), 0xFF0C2A45.toInt().at(a), 0xFF10394A.toInt().at(a), sideways = true))
        line(c, 1f, t.line)
      }
      "study" -> {
        fill(c, fill)
        if (big) {
          // Stitched leather.
          paint.shader = null
          paint.style = Paint.Style.FILL
          paint.color = 0xCCB98A56.toInt()
          val (dash, step, by) = Triple(kit.dp(7), kit.dp(12), kit.dp(5))
          var x = box.left + kit.dp(10)
          while (x + dash < box.right - kit.dp(8)) {
            for (y in listOf(box.top + by, box.bottom - by)) c.drawRect(x, y - kit.dp(0.6f), x + dash, y + kit.dp(0.6f), paint)
            x += step
          }
        } else {
          line(c, 1f, 0x80B98A56.toInt())
        }
      }
      "hifi" -> {
        fill(c, 0, slope(0xFF3A3D40.toInt().at(a), 0xFF1F2123.toInt().at(a)))
        line(c, 1f, 0xFF0C0D0E.toInt())
        line(c, 0.75f, 0x2EFFFFFF, 1f)
      }
      "vhs" -> {
        fill(c, fill)
        if (big) top(c, 3f, intArrayOf(0xFFFF3B52.toInt(), 0xFFF7C52D.toInt(), 0xFF4FD08A.toInt(), 0xFF3D7BFF.toInt()), steps = true)
        else line(c, 1f, t.line)
      }
      "mochi" -> {
        fill(c, fill)
        fill(c, 0, LinearGradient(0f, box.top, 0f, box.bottom, intArrayOf(0x33FFFFFF, 0, 0, 0x40140622),
          floatArrayOf(0f, min(0.3f, kit.dp(10) / box.height()), max(0.7f, 1 - kit.dp(12) / box.height()), 1f), Shader.TileMode.CLAMP))
      }
      "poster" -> {
        fill(c, fill)
        line(c, 2f, t.text)
      }
      "magazine" -> {
        fill(c, fill)
        top(c, 1.5f, intArrayOf(t.text))
      }
      "festival" -> {
        fill(c, fill)
        if (big) top(c, 5f, intArrayOf(0xFFA5693A.toInt(), 0xFF5A3318.toInt())) else line(c, 1f, t.line)
      }
      else -> {
        fill(c, fill)
        line(c, 1f, t.line)
      }
    }
  }

  override fun setAlpha(alpha: Int) {}
  override fun setColorFilter(f: ColorFilter?) {}

  @Deprecated("Deprecated in Java")
  override fun getOpacity() = PixelFormat.TRANSLUCENT
}

/** A stretch of the timeline (px): an opening's or an ending's, or not. */
class Stretch(val from: Float, val to: Float, val marked: Boolean)

/** The timeline and its knob, the theme's way. */
class Rail(private val kit: Kit, private val style: Style) {
  private val t = kit.theme
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val path = Path()
  private val r = RectF()
  private val rest = 0x3DFFFFFF
  private val buffered = 0x6BFFFFFF

  private fun shade(marked: Boolean, done: Boolean, loaded: Boolean) = when {
    marked && done -> t.marked
    marked -> t.marked.at(if (loaded) 0.8f else 0.64f)
    done -> t.played
    loaded -> buffered
    else -> rest
  }

  private fun box(c: Canvas, x0: Float, y0: Float, x1: Float, y1: Float, color: Int, radius: Float = 0f) {
    if (x1 <= x0) return
    paint.shader = null
    paint.style = Paint.Style.FILL
    paint.color = color
    r.set(x0, y0, x1, y1)
    if (radius > 0) c.drawRoundRect(r, radius, radius, paint) else c.drawRect(r, paint)
  }

  /**
   * [parts] from [left] to [right] around [cy], played as far as [at] and
   * loaded as far as [loaded] (px). [grow]: 0, or up to 1 under a finger.
   */
  fun draw(c: Canvas, parts: List<Stretch>, left: Float, right: Float, cy: Float, at: Float, loaded: Float, grow: Float, member: Boolean) {
    val more = if (style.thick <= 5f) 3f * grow else 1.5f * grow
    val h = kit.dp((if (member) style.thick * 0.8f else style.thick) + more)
    val (y0, y1) = cy - h / 2 to cy + h / 2
    when (style.track) {
      Groove.BLOCKS -> {
        val on = kit.dp(style.block)
        val step = on + kit.dp(style.gap)
        var x = left
        while (x + on <= right + 1) {
          val mid = x + on / 2
          val marked = parts.any { it.marked && mid >= it.from && mid < it.to }
          box(c, x, y0, x + on, y1, shade(marked, mid <= at, mid <= loaded))
          x += step
        }
      }
      Groove.FRAMED -> {
        val edge = kit.dp(1.5f)
        box(c, left, y0, right, y1, Colors.WHITE)
        box(c, left + edge, y0 + edge, right - edge, y1 - edge, 0xFF0A0C24.toInt())
        c.save()
        c.clipRect(left + edge, y0 + edge, right - edge, y1 - edge)
        for (p in parts) {
          box(c, p.from, y0, min(p.to, loaded), y1, shade(p.marked, false, true))
          if (p.marked) box(c, max(p.from, loaded), y0, p.to, y1, shade(true, false, false))
          val end = min(p.to, at)
          box(c, p.from, y0, end, y1, shade(p.marked, true, true))
          box(c, p.from, y0 + edge, end, y0 + edge + kit.dp(1.5f), 0xB3FFFFFF.toInt())
        }
        c.restore()
      }
      else -> for (p in parts) {
        val radius = if (style.track == Groove.SQUARE) 0f else h / 2
        if (p.to - p.from < 0.5f) continue
        val end = min(p.to, at)
        if (style.track == Groove.TUBE && end > p.from) {
          for ((w, a) in listOf(5f to 0.12f, 3f to 0.2f, 1.5f to 0.3f)) {
            box(c, p.from - kit.dp(w), y0 - kit.dp(w), end + kit.dp(w), y1 + kit.dp(w), shade(p.marked, true, true).at(a), radius + kit.dp(w))
          }
        }
        path.reset()
        r.set(p.from, y0, p.to, y1)
        path.addRoundRect(r, radius, radius, Path.Direction.CW)
        c.save()
        c.clipPath(path)
        box(c, p.from, y0, p.to, y1, shade(p.marked, false, false))
        box(c, max(p.from, at), y0, min(p.to, loaded), y1, shade(p.marked, false, true).let { if (p.marked) it.at(0.3f) else 0x33FFFFFF })
        val color = shade(p.marked, true, true)
        box(c, p.from, y0, end, y1, color)
        if (style.track == Groove.PUFFY && end > p.from) {
          paint.color = Colors.BLACK
          paint.shader = LinearGradient(0f, y0, 0f, y1, intArrayOf(0xB3FFFFFF.toInt(), 0x1AFFFFFF, 0), null, Shader.TileMode.CLAMP)
          r.set(p.from, y0, end, y1)
          c.drawRect(r, paint)
          paint.shader = null
        }
        c.restore()
      }
    }
  }

  private fun dot(c: Canvas, x: Float, cy: Float, radius: Float, color: Int) {
    paint.shader = null
    paint.style = Paint.Style.FILL
    paint.color = color
    c.drawCircle(x, cy, radius, paint)
  }

  /** [x], [cy]: its middle. */
  fun knob(c: Canvas, x: Float, cy: Float, grow: Float) {
    val s = 1 + 0.4f * grow
    fun dp(v: Float) = kit.dp(v)
    val dark = 0x59000000
    when (style.knob) {
      Knob.DOT -> {
        val (size, color) = when (t.key) {
          "billboard" -> 6.5f to t.played
          "magazine" -> 5f to t.played
          "mochi" -> 9f to t.accent
          else -> 6.5f to Colors.WHITE
        }
        if (t.key == "neon" || t.key == "aurora") {
          for ((w, a) in listOf(8f to 0.12f, 5f to 0.2f, 2.5f to 0.35f)) dot(c, x, cy, dp(size * s + w), t.played.at(a))
        } else {
          dot(c, x, cy + dp(1f), dp(size * s + 1f), dark)
        }
        dot(c, x, cy, dp(size * s), color)
        if (t.key == "mochi") dot(c, x - dp(1.5f), cy - dp(3f * s), dp(3.2f * s), 0x73FFFFFF)
      }
      Knob.RINGED -> {
        dot(c, x, cy + dp(1f), dp(8.5f * s + 1f), dark)
        dot(c, x, cy, dp(8.5f * s), t.played)
        dot(c, x, cy, dp(4.5f * s), if (t.key == "console") Colors.WHITE else 0xFF2A1208.toInt())
      }
      Knob.TICK -> {
        val (w, h, color) = when (t.key) {
          "cockpit" -> Triple(3f, 20f, t.accent)
          "vhs" -> Triple(4f, 16f, Colors.WHITE)
          else -> Triple(2f, 16f, Colors.WHITE)
        }
        val half = dp(w * s) / 2
        box(c, x - half - dp(1f), cy - dp(h / 2 + 1f), x + half + dp(1f), cy + dp(h / 2 + 1f), dark)
        box(c, x - half, cy - dp(h / 2), x + half, cy + dp(h / 2), color)
      }
      Knob.BLOCK -> {
        val (w, h) = when (t.key) {
          "sumi" -> 12f to 12f
          "poster" -> 6f to 18f
          "manga" -> 9f to 17f
          else -> 8f to 18f
        }
        val (color, edge) = when (t.key) {
          "sumi" -> t.accent to t.text
          "manga" -> Colors.WHITE to Colors.BLACK
          "quest" -> t.accent to Colors.WHITE
          else -> t.text to dark
        }
        val (hw, hh) = dp(w * s) / 2 to dp(h * (1 + 0.15f * grow)) / 2
        val line = dp(1.5f)
        box(c, x - hw - line, cy - hh - line, x + hw + line, cy + hh + line, edge)
        box(c, x - hw, cy - hh, x + hw, cy + hh, color)
      }
      Knob.DIAMOND -> for ((size, color) in listOf(10f to 0xFF3A1206.toInt(), 8.5f to 0xFFF3D48B.toInt(), 4.5f to 0xFFC9973F.toInt())) {
        val d = dp(size * s)
        path.reset()
        path.moveTo(x, cy - d)
        path.lineTo(x + d, cy)
        path.lineTo(x, cy + d)
        path.lineTo(x - d, cy)
        path.close()
        paint.shader = null
        paint.style = Paint.Style.FILL
        paint.color = color
        c.drawPath(path, paint)
      }
      Knob.FADER -> {
        val (hw, hh) = dp(6.5f * s) to dp(10f)
        box(c, x - hw, cy - hh + dp(2f), x + hw, cy + hh + dp(2f), dark, dp(3f))
        box(c, x - hw, cy - hh, x + hw, cy + hh, Colors.WHITE, dp(3f))
        paint.color = Colors.BLACK
        paint.shader = LinearGradient(0f, cy - hh, 0f, cy + hh, 0xFFD3D6D8.toInt(), 0xFF85898C.toInt(), Shader.TileMode.CLAMP)
        r.set(x - hw, cy - hh + dp(1f), x + hw, cy + hh)
        c.drawRoundRect(r, dp(3f), dp(3f), paint)
        box(c, x - dp(1f), cy - dp(6.5f), x + dp(1f), cy + dp(6.5f), 0xFF1F2123.toInt())
      }
      Knob.BLOSSOM -> {
        val d = dp(9.5f * s)
        paint.shader = null
        for ((k, color) in listOf(1.14f to 0xFFC2497D.toInt(), 1f to 0xFFFFD3E3.toInt())) {
          paint.style = Paint.Style.FILL
          paint.color = color
          for (i in 0 until 5) {
            c.save()
            c.rotate(i * 72f, x, cy)
            path.reset()
            val e = d * k
            path.moveTo(x, cy + d * 0.12f)
            path.cubicTo(x - e * 0.5f, cy - e * 0.3f, x - e * 0.5f, cy - e * 0.85f, x - e * 0.17f, cy - e)
            path.lineTo(x, cy - e * 0.82f)
            path.lineTo(x + e * 0.17f, cy - e)
            path.cubicTo(x + e * 0.5f, cy - e * 0.85f, x + e * 0.5f, cy - e * 0.3f, x, cy + d * 0.12f)
            path.close()
            c.drawPath(path, paint)
            c.restore()
          }
        }
        dot(c, x, cy, d * 0.2f, 0xFFE2558F.toInt())
      }
      Knob.LANTERN -> {
        val (hw, hh) = dp(7f * s) to dp(9.5f * s)
        for ((w, a) in listOf(7f to 0.12f, 4f to 0.2f, 2f to 0.3f)) {
          box(c, x - hw - dp(w), cy - hh - dp(w), x + hw + dp(w), cy + hh + dp(w), 0xFFFF963C.toInt().at(a), hw + dp(w))
        }
        box(c, x - hw * 0.6f, cy - hh, x + hw * 0.6f, cy + hh, 0xFF15101A.toInt(), dp(1.5f))
        paint.color = Colors.BLACK
        paint.shader = LinearGradient(0f, cy - hh, 0f, cy + hh, intArrayOf(0xFFFF9A3C.toInt(), 0xFFFFE9A8.toInt(), 0xFFFF9A3C.toInt()), null, Shader.TileMode.CLAMP)
        r.set(x - hw, cy - hh + dp(2f), x + hw, cy + hh - dp(2f))
        c.drawRoundRect(r, hw * 0.8f, hw * 0.8f, paint)
        paint.shader = null
      }
    }
  }
}
