package app.ichioshi.games

import android.content.Context
import android.util.Log
import com.winlator.container.Container
import com.winlator.contents.AdrenotoolsManager
import com.winlator.core.DXVKHelper
import com.winlator.core.KeyValueSet
import com.winlator.core.TarCompressorUtils
import com.winlator.core.WineRegistryEditor
import com.winlator.core.envvars.EnvVars
import com.winlator.xenvironment.ImageFs
import java.io.File

/**
 * A game's Wine made ready to run it, each launch (as GameNative does it,
 * for its Android-libc containers): graphics through GameNative's Vulkan
 * wrapper over the GPU's Turnip driver or the phone's own (OpenGL through
 * zink), Direct3D through DXVK (see Graphics), sound through the runtime's
 * ALSA server.
 */
object GameSetup {
    private const val TAG = "IchioshiGame"
    private const val GN_DRIVERS = "https://downloads.gamenative.app/graphics_driver"
    private val DRIVER_PARTS = mapOf(
        "wrapper" to "$GN_DRIVERS/wrapper-20261127.tzst",
        "wrapper-gamenative" to "$GN_DRIVERS/wrapper-gamenative-20261127.tzst",
        "extra_libs" to "$GN_DRIVERS/extra_libs-20261120.tzst",
        "zink_dlls" to "$GN_DRIVERS/zink_dlls.tzst",
    )

    private fun part(context: Context, id: String, into: File, say: RuntimeParts.Say) {
        val file = File(RuntimeParts.root(context), "downloads/graphics-$id.tzst")
        RuntimeParts.download(DRIVER_PARTS.getValue(id), file) { say.say("Downloading the graphics driver ($id)…", it) }
        say.say("Unpacking the graphics driver ($id)…", null)
        if (!TarCompressorUtils.extract(TarCompressorUtils.Type.ZSTD, file, into)) {
            throw java.io.IOException("the graphics driver ($id) didn't unpack")
        }
    }

    fun prepare(
        context: Context,
        container: Container,
        imageFs: ImageFs,
        env: EnvVars,
        graphics: Graphics.Choice,
        driver: String?,
        gameDir: String?,
        say: RuntimeParts.Say,
    ) {
        val root = imageFs.rootDir
        drives(container, root, gameDir)
        cjkFonts(container)
        wineFonts(container, imageFs)
        bareDesktop(container)
        androidLibrariesFirst(imageFs)
        // GameNative's Vulkan wrapper and its libraries, once.
        val stamp = File(RuntimeParts.root(context), ".graphics-" + graphics.wrapper)
        if (!stamp.exists()) {
            part(context, graphics.wrapper, root, say)
            part(context, "extra_libs", root, say)
            stamp.writeText("1")
        }
        if (container.getExtra("ichioshiZinkDlls").isEmpty()) {
            part(context, "zink_dlls", File(root, ImageFs.WINEPREFIX + "/drive_c/windows"), say)
            container.putExtra("ichioshiZinkDlls", "1")
        }

        // Direct3D through DXVK (its DLLs into the prefix): the one that
        // works with the GPU's driver.
        say.say("Setting up its graphics…", null)
        if (container.getExtra("ichioshiDxvk") != graphics.dxvk) {
            Graphics.dxvk(context, File(root, ImageFs.WINEPREFIX + "/drive_c/windows"), graphics.dxvk, say)
            container.putExtra("ichioshiDxvk", graphics.dxvk)
        }
        val dxwrapperConfig = KeyValueSet(Container.DEFAULT_DXWRAPPERCONFIG).apply { put("version", graphics.dxvk) }
        try {
            DXVKHelper.setEnvVars(context, dxwrapperConfig, env)
        } catch (e: Exception) {
            Log.w(TAG, "DXVK's settings", e)
        }
        // (DXVK's and Vulkan's problems written in the Wine log.)
        env.put("DXVK_LOG_LEVEL", "info")
        env.put("DXVK_LOG_PATH", "none")
        env.put("VK_LOADER_DEBUG", "error,warn")
        env.put("WRAPPER_LOG_LEVEL", "warn")
        // Microsoft's Windows components (Direct3D's helpers, DirectSound,
        // Visual C++ 2010, the Windows Media decoders), as GameNative has them.
        val components = WinComponents.install(context, container, File(root, ImageFs.WINEPREFIX + "/drive_c/windows"), say)
        env.put(
            "WINEDLLOVERRIDES",
            "d3d8,d3d9,d3d10,d3d10_1,d3d10core,d3d11,dxgi=n,b" + if (components.isNotEmpty()) ";$components=n,b" else "",
        )

        // Vulkan: the wrapper's ICD over the GPU's driver; OpenGL: zink.
        env.put("MESA_VK_WSI_DEBUG", "sw")
        env.put("VK_ICD_FILENAMES", imageFs.shareDir.path + "/vulkan/icd.d/wrapper_icd.aarch64.json")
        env.put("GALLIUM_DRIVER", "zink")
        env.put("LIBGL_KOPPER_DISABLE", "true")
        env.put("vblank_mode", "0")
        // The GPU's Turnip driver, through Adrenotools (none: the phone's
        // own, GameNative's "System").
        if (driver != null) {
            try {
                AdrenotoolsManager(context).setDriverById(env, imageFs, driver)
            } catch (e: Exception) {
                Log.w(TAG, "the graphics driver", e)
            }
        }
        // Vulkan's patch version, as Android says it (not asked of the
        // driver natively: where there's no Vulkan device that crashes).
        val patch = context.packageManager.systemAvailableFeatures
            .firstOrNull { it.name == android.content.pm.PackageManager.FEATURE_VULKAN_HARDWARE_VERSION }
            ?.version?.and(0xfff) ?: 0
        env.put("WRAPPER_VK_VERSION", "1.3.$patch")
        env.put("WRAPPER_MAX_IMAGE_COUNT", "0")
        env.put("MESA_VK_WSI_PRESENT_MODE", "mailbox")
        env.put("WRAPPER_RESOURCE_TYPE", "auto")
        env.put("WRAPPER_DISABLE_PRESENT_WAIT", "0")
        // Each frame finished before it's shown (GameNative's "Sync frame"):
        // the player's X server copies a presented frame at once, not
        // waiting for its fence, and a full-screen game's bottom rows (the
        // GPU's last) flickered with an unfinished one's.
        env.put("MESA_VK_WSI_DEBUG", "forcesync")
        env.put("WRAPPER_EMULATE_BCN", "3")
        env.put("WRAPPER_USE_BCN_CACHE", "0")
        env.put("WRAPPER_BCN_GPU", "0")
        env.put("WRAPPER_ASTC_BLOCK", "8x8")

        // Sound: the runtime's ALSA server.
        if (container.getExtra("audioDriver") != "alsa") {
            try {
                WineRegistryEditor(File(root, ImageFs.WINEPREFIX + "/user.reg")).use {
                    it.setStringValue("Software\\Wine\\Drivers", "Audio", "alsa")
                }
                container.putExtra("audioDriver", "alsa")
            } catch (e: Exception) {
                Log.w(TAG, "the sound driver", e)
            }
        }
        container.saveData()
    }

    /**
     * Android's own libraries, for Android's: the runtime has libraries by
     * the same names (OpenSSL's libcrypto.so for one), and its folder comes
     * first in the library path, so a system library asking for "libcrypto.so"
     * (Samsung's libsqlite, which the Vulkan driver's loading pulls in) got
     * OpenSSL 3, not Android's BoringSSL, and failed: no Vulkan driver, no
     * Direct3D. The runtime's own programs ask for these by their versioned
     * names (libcrypto.so.3), so its links by the plain names are put aside.
     */
    private fun androidLibrariesFirst(imageFs: ImageFs) {
        val lib = File(imageFs.rootDir, "usr/lib")
        val aside = File(lib, "ichioshi-aside")
        for (name in listOf("libcrypto.so", "libssl.so", "libjpeg.so", "libxml2.so", "libvulkan.so")) {
            val link = File(lib, name)
            if (!java.nio.file.Files.isSymbolicLink(link.toPath())) continue
            aside.mkdirs()
            File(aside, name).delete()
            if (!link.renameTo(File(aside, name))) Log.w(TAG, "couldn't put aside $name")
        }
    }

    /**
     * Its drives, made again each launch (as GameNative does): C: its Windows
     * folder, Z: the runtime's system, D: the game's own folder.
     */
    private fun drives(container: Container, root: File, gameDir: String?) {
        val dos = File(container.rootDir, ".wine/dosdevices")
        dos.mkdirs()
        dos.listFiles()?.filter { it.name.matches(Regex("[a-z]:")) }?.forEach { it.delete() }
        fun link(target: String, name: String) {
            try {
                android.system.Os.symlink(target, File(dos, name).path)
            } catch (e: Exception) {
                Log.w(TAG, "drive $name", e)
            }
        }
        link("../drive_c", "c:")
        link(root.canonicalPath, "z:")
        if (!gameDir.isNullOrEmpty()) link(gameDir, "d:")
    }

    /**
     * Wine's desktop ("ichioshi", GameActivity's) without a shell or a system
     * tray, as GameNative's game sessions have it (WineThemeManager): a
     * taskbar or tray is above every window, a full-screen game's too, and
     * Wine doesn't draw the game under it. (A desktop not named "shell" has no
     * shell already; the tray would show once a program puts an icon in it.)
     */
    private fun bareDesktop(container: Container) {
        try {
            File(container.rootDir, ".wine/user.reg").takeIf { it.isFile }?.let { reg ->
                WineRegistryEditor(reg).use { r ->
                    r.setCreateKeyIfNotExist(true)
                    r.setDwordValue("Software\\Wine\\Explorer\\Desktops\\ichioshi", "EnableShell", 0)
                    r.setDwordValue("Software\\Wine\\Explorer\\Desktops\\ichioshi", "ShowSystray", 0)
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "the desktop's settings", e)
        }
    }

    /**
     * Wine's own fonts (Tahoma, its UI font, and the rest, in its data folder)
     * in its Windows' Fonts folder too, registered there by their file names
     * as Windows has them. DirectWrite (what browsers and newer programs draw
     * text with) takes its fonts from that registry key and that folder only,
     * and Wine registers its own by a path of its own DirectWrite can't open:
     * without a Tahoma, Steam's browser, asking which font has a plain Latin
     * character, was told "none" and asked again, until its stack ran out.
     */
    private fun wineFonts(container: Container, imageFs: ImageFs) {
        val from = File(imageFs.winePath ?: return, "share/wine/fonts")
        if (!from.isDirectory) return
        // Wine's file, its name in Windows' Fonts, and its registry name.
        val faces = listOf(
            Triple("tahoma.ttf", "tahoma.ttf", "Tahoma (TrueType)"),
            Triple("tahomabd.ttf", "tahomabd.ttf", "Tahoma Bold (TrueType)"),
            Triple("symbol.ttf", "symbol.ttf", "Symbol (TrueType)"),
            Triple("wingding.ttf", "wingdings.ttf", "Wingdings (TrueType)"),
            Triple("webdings.ttf", "webdings.ttf", "Webdings (TrueType)"),
            Triple("marlett.ttf", "marlett.ttf", "Marlett (TrueType)"),
        )
        try {
            val fonts = File(container.rootDir, ".wine/drive_c/windows/Fonts").apply { mkdirs() }
            val there = faces.filter { (wine, windows, _) ->
                val font = File(from, wine)
                if (!font.isFile) return@filter false
                val copy = File(fonts, windows)
                if (copy.length() != font.length()) font.copyTo(copy, overwrite = true)
                true
            }
            File(container.rootDir, ".wine/system.reg").takeIf { it.isFile }?.let { reg ->
                WineRegistryEditor(reg).use { r ->
                    r.setCreateKeyIfNotExist(true)
                    for ((_, windows, name) in there) {
                        r.setStringValue("Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts", name, windows)
                    }
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "Wine's fonts", e)
        }
    }

    /**
     * Japanese, Chinese and Korean text: the phone's own Noto Sans CJK in its
     * Windows' fonts, standing in for Windows' Japanese, Chinese and Korean
     * fonts, and linked to the others (their missing characters drawn from
     * it).
     */
    private fun cjkFonts(container: Container) {
        val font = File("/system/fonts/NotoSansCJK-Regular.ttc")
        if (!font.isFile) {
            Log.w(TAG, "no CJK font on this phone (${font.path})")
            return
        }
        try {
            val fonts = File(container.rootDir, ".wine/drive_c/windows/Fonts").apply { mkdirs() }
            val copy = File(fonts, font.name)
            if (copy.length() != font.length()) font.copyTo(copy, overwrite = true)
            val face = "Noto Sans CJK JP"
            File(container.rootDir, ".wine/user.reg").takeIf { it.isFile }?.let { reg ->
                WineRegistryEditor(reg).use { r ->
                    r.setCreateKeyIfNotExist(true)
                    for (name in listOf(
                        "MS Gothic", "MS PGothic", "MS UI Gothic", "MS Mincho", "MS PMincho",
                        "Meiryo", "Meiryo UI", "Yu Gothic", "Yu Gothic UI", "Yu Mincho",
                        "SimSun", "NSimSun", "SimHei", "Microsoft YaHei", "MingLiU", "PMingLiU",
                        "Microsoft JhengHei", "Gulim", "Dotum", "Batang", "Malgun Gothic",
                    )) r.setStringValue("Software\\Wine\\Fonts\\Replacements", name, face)
                }
            }
            File(container.rootDir, ".wine/system.reg").takeIf { it.isFile }?.let { reg ->
                WineRegistryEditor(reg).use { r ->
                    r.setCreateKeyIfNotExist(true)
                    for (name in listOf(
                        "Tahoma", "MS Shell Dlg", "MS Shell Dlg 2", "Arial", "Microsoft Sans Serif",
                        "Segoe UI", "Times New Roman", "Courier New", "Lucida Sans Unicode", "Verdana",
                    )) r.setMultiStringValue(
                        "Software\\Microsoft\\Windows NT\\CurrentVersion\\FontLink\\SystemLink",
                        name,
                        "${font.name},$face",
                    )
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "the CJK fonts", e)
        }
    }
}
