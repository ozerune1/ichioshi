package app.ichioshi.games

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Valve's list of the 64-bit Steam client's packages, as Ichioshi reads it. */
class SteamWindowsTest {
    @Test
    fun readsEachPackagesOwnZip() {
        val text = javaClass.classLoader!!.getResource("steam_client_win64.manifest")!!.readText()
        val list = SteamWindows.clientPackages(text)
        assertEquals(
            "every package (not its regions' variants)",
            listOf(
                "tenfoot_images_all", "steamui_websrc_all", "resources_misc_all", "resources_hidpi_all",
                "resources_all", "strings_en_all", "strings_all", "public_all", "bins_hardware_all",
                "steamui_websrc_sounds_all", "steamui_websrc_movies_all", "bins_codecs_win64",
                "bins_misc_win64", "bins_hardware_win64", "bins_win64", "bins_cef_win64",
                "bins_webhelpers_win64", "steam_win64",
            ),
            list.map { it.first },
        )
        val byName = list.toMap()
        // (A package with its regions' variants nested: its own zip.)
        val steam = byName.getValue("steam_win64")
        assertTrue(steam.file, steam.file.startsWith("steam_win64.zip."))
        assertEquals(2696423L, steam.size)
        assertTrue(byName.getValue("bins_cef_win64").sha2.length == 64)
        assertTrue(list.none { it.first == "version" || it.first == "ostype" })
    }

    /** A package's zip, past Valve's header before its first entry, unpacked. */
    @Test
    fun unpacksAZipAfterValvesHeader() {
        val dir = java.nio.file.Files.createTempDirectory("steam-zip").toFile()
        val zip = java.io.File(dir, "pkg.zip")
        zip.outputStream().use { out ->
            out.write(ByteArray(20) { 0x24 })
            java.util.zip.ZipOutputStream(out).use { z ->
                z.putNextEntry(java.util.zip.ZipEntry("bin/cef/cef.win64/steamwebhelper.exe"))
                z.write("MZ".toByteArray())
                z.closeEntry()
                z.putNextEntry(java.util.zip.ZipEntry("../outside.txt"))
                z.write("no".toByteArray())
                z.closeEntry()
            }
        }
        val to = java.io.File(dir, "Steam")
        assertEquals(1, SteamWindows.unzip(zip, to))
        assertEquals("MZ", java.io.File(to, "bin/cef/cef.win64/steamwebhelper.exe").readText())
        assertTrue(!java.io.File(dir, "outside.txt").exists())
    }
}
