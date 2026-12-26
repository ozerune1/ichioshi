package app.ichioshi

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The player knows every theme the app has (src/look.rs), and has its letters. */
class PlayerThemeTest {
  private val repo = File("../../../../..")
  private val looks = File(repo, "src/look.rs").readText()

  @Test
  fun everyThemeHasItsStyle() {
    val keys = Regex("""^    \w+ "([a-z]+)" "[^"]+" "[^"]+"$""", RegexOption.MULTILINE).findAll(looks).map { it.groupValues[1] }.toSet()
    assertTrue("keys read from look.rs: $keys", "studio" in keys && keys.size == 21)
    assertEquals(keys - "studio", STYLES.keys)
  }

  @Test
  fun itsFontsAreInTheApp() {
    for ((key, s) in STYLES) for (font in listOf(s.medium, s.semibold, s.bold, s.display)) {
      assertTrue("$key: $font", File(repo, "assets/fonts/themes/$font.ttf").isFile)
    }
  }

  @Test
  fun itsColorsAreSent() {
    val used = Regex("""color\("([a-z0-9-]+)"""").findAll(File("src/main/java/app/ichioshi/PlayerTheme.kt").readText())
      .map { it.groupValues[1] }.toSet()
    assertTrue(used.size > 10)
    for (name in used) assertTrue("--$name isn't in Look::css", "\"--$name\": css(" in looks)
  }

  @Test
  fun readsColors() {
    assertEquals(0xFF8B7CFF.toInt(), rgba("#8b7cffff"))
    assertEquals(0x1AFFFFFF, rgba("#ffffff1a"))
    assertNull(rgba("#fff"))
    assertNull(rgba("nothing"))
    assertEquals(0x80FF0000.toInt(), 0xFFFF0000.toInt().at(0.5f))
    // Half white over black, solid.
    assertEquals(0xFF808080.toInt(), 0x80FFFFFF.toInt().over(0xFF000000.toInt()))
  }
}
