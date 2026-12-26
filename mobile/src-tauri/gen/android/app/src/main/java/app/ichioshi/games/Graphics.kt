package app.ichioshi.games

import android.content.Context
import android.net.Uri
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.GLES20
import android.util.Log
import com.winlator.contents.AdrenotoolsManager
import com.winlator.core.TarCompressorUtils
import java.io.File
import java.util.Locale
import java.util.zip.ZipFile

/**
 * The graphics a phone's GPU gets, as GameNative chooses them (its
 * ContainerUtils.setContainerDefaults): a Turnip driver built for the GPU's
 * family (or the phone's own Vulkan driver), a DXVK that works with it, and
 * the Vulkan wrapper in between. All from GameNative's download server.
 */
object Graphics {
    private const val TAG = "IchioshiGame"
    private const val GN = "https://downloads.gamenative.app"

    /** What a GPU gets: its Turnip driver (GameNative's id; null: the
     * phone's own), its DXVK, its wrapper (a graphics-driver part). */
    data class Choice(val driver: String?, val dxvk: String, val wrapper: String)

    /** GameNative's Turnip builds, by its id. */
    private val DRIVERS = mapOf(
        "Turnip v26.2.0 R4" to "$GN/drivers/Turnio_v26.2.0_R4.zip",
        "Turnip v26.1.0 A12 Fix" to "$GN/drivers/Turnip_v26.1.0_A12Fix.zip",
        "Rutabaga-26.10.10" to "$GN/drivers/Turnip_Rutabaga_26.10.10.zip",
        "Turnip Adreno Driver T26 (@Mr_Purple_666)" to "$GN/drivers/turnip_mrpurple_T26-toasted.adpkg.zip",
        "Turnip Gen8 V30" to "$GN/drivers/Turnip_Gen8_V30.zip",
    )

    fun choose(renderer: String): Choice {
        val r = renderer.lowercase(Locale.ENGLISH)
        val adreno = "adreno" in r
        fun model(pattern: String) = adreno && Regex("\\b($pattern)\\b").containsMatchIn(r)
        // DXVK 1.10.3 (async): what GameNative's own known-good settings
        // give a visual novel on a Snapdragon 8 Elite (its general default
        // there, 2.4.1-gplasync, is for heavier games); visual novels'
        // engines are old Direct3D 9 to 11 ones.
        val dxvk = "async-1.10.3"
        return when {
            // Adreno 6xx and 7xx (the 710, 720 and 732 with the phone's own).
            model("[67][0-9]{2}") -> Choice(
                if (model("710|720|732")) null else "Turnip v26.2.0 R4",
                if (model("6[0-9]{2}")) "1.11.1-sarek" else dxvk,
                "wrapper",
            )
            model("a12") -> Choice("Turnip v26.1.0 A12 Fix", dxvk, "wrapper")
            model("85[0-9]") -> Choice("Rutabaga-26.10.10", dxvk, "wrapper")
            model("84[0-9]") -> Choice("Turnip Adreno Driver T26 (@Mr_Purple_666)", dxvk, "wrapper")
            // (A Snapdragon 8 Elite's.)
            model("83[0-9]") -> Choice("Turnip Gen8 V30", dxvk, "wrapper")
            // Other GPUs (Mali, Xclipse, …): their own driver.
            else -> Choice(null, "async-1.10.3", if (adreno) "wrapper" else "wrapper-gamenative")
        }
    }

    /** The GPU's name ("Adreno (TM) 830"), as its OpenGL ES says (asked
     * once, then remembered). */
    fun renderer(context: Context): String {
        val prefs = context.getSharedPreferences("ichioshi-gpu", Context.MODE_PRIVATE)
        prefs.getString("renderer", null)?.takeIf { it.isNotEmpty() }?.let { return it }
        val name = try {
            askRenderer()
        } catch (e: Exception) {
            Log.w(TAG, "the GPU's name", e)
            ""
        }
        if (name.isNotEmpty()) prefs.edit().putString("renderer", name).apply()
        return name
    }

    private fun askRenderer(): String {
        val display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        val version = IntArray(2)
        if (!EGL14.eglInitialize(display, version, 0, version, 1)) return ""
        val configs = arrayOfNulls<EGLConfig>(1)
        val count = IntArray(1)
        val wanted = intArrayOf(
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT,
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
            EGL14.EGL_NONE,
        )
        if (!EGL14.eglChooseConfig(display, wanted, 0, configs, 0, 1, count, 0) || count[0] == 0) return ""
        val config = configs[0] ?: return ""
        val gl = EGL14.eglCreateContext(
            display, config, EGL14.EGL_NO_CONTEXT,
            intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE), 0,
        )
        val surface = EGL14.eglCreatePbufferSurface(
            display, config, intArrayOf(EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE), 0,
        )
        return try {
            EGL14.eglMakeCurrent(display, surface, surface, gl)
            GLES20.glGetString(GLES20.GL_RENDERER) ?: ""
        } finally {
            EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
            EGL14.eglDestroySurface(display, surface)
            EGL14.eglDestroyContext(display, gl)
        }
    }

    /** Its Turnip driver, installed: the name it goes by for Adrenotools
     * (null: the phone's own driver, or it couldn't be had). */
    fun driver(context: Context, id: String, say: RuntimeParts.Say): String? {
        val url = DRIVERS[id] ?: return null
        val manager = AdrenotoolsManager(context)
        val stamp = File(RuntimeParts.root(context), ".driver-" + id.replace(Regex("[^A-Za-z0-9.]+"), "_"))
        if (stamp.isFile) {
            val name = stamp.readText()
            if (name in manager.enumarateInstalledDrivers()) return name
        }
        val zip = File(RuntimeParts.root(context), "downloads/driver-" + url.substringAfterLast('/'))
        return try {
            RuntimeParts.download(url, zip) { say.say("Downloading the graphics driver…", it) }
            say.say("Installing the graphics driver…", null)
            // (Its name, from its meta.json: installed already under it,
            // Adrenotools won't install it again.)
            val named = ZipFile(zip).use { z ->
                z.getEntry("meta.json")?.let { e ->
                    org.json.JSONObject(z.getInputStream(e).bufferedReader().readText()).optString("name")
                }
            }.orEmpty()
            val name = if (named.isNotEmpty() && named in manager.enumarateInstalledDrivers()) named
            else manager.installDriver(Uri.fromFile(zip))
            zip.delete()
            name.ifEmpty { null }?.also { stamp.writeText(it) }
        } catch (e: Exception) {
            Log.w(TAG, "the graphics driver $id", e)
            null
        }
    }

    /** Its DXVK, in a game's Windows (once for each version). */
    fun dxvk(context: Context, windows: File, version: String, say: RuntimeParts.Say) {
        val file = File(RuntimeParts.root(context), "downloads/dxvk-$version.tzst")
        RuntimeParts.download("$GN/dxwrapper/dxvk-$version.tzst", file) { say.say("Downloading DXVK…", it) }
        say.say("Installing DXVK…", null)
        if (!TarCompressorUtils.extract(TarCompressorUtils.Type.ZSTD, file, windows)) {
            throw java.io.IOException("couldn't unpack DXVK $version")
        }
    }
}
