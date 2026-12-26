package app.ichioshi.games

import android.content.Context
import android.net.Uri
import android.util.Log
import app.ichioshi.games.compat.ProgressCallback
import com.winlator.contents.ContentProfile
import com.winlator.contents.ContentsManager
import com.winlator.core.TarCompressorUtils
import com.winlator.xenvironment.ImageFs
import org.json.JSONArray
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.CountDownLatch

/**
 * The game runtime's parts, downloaded the first time a game's played (none
 * are shipped in the app): GameNative's native libraries and its Linux
 * image (Android's own libc), Proton built for ARM (arm64ec), the FEX x86
 * emulator, DXVK, and the Turnip graphics driver. From their projects'
 * GitHub releases; the image and the Wine prefix's patterns from
 * GameNative's own downloads, the only place they're published.
 */
object RuntimeParts {
    private const val TAG = "IchioshiRuntime"

    /** GameNative's tree the native libraries come from (pinned). */
    private const val GN_COMMIT = "16bc89211bbc9649281e8fd80a83edad8a536ab5"
    private const val GN_RAW = "https://raw.githubusercontent.com/utkarshdalal/GameNative/$GN_COMMIT/app/src"
    private val NATIVE_LIBS = listOf(
        "modern/jniLibs/arm64-v8a/libextras.so",
        "modern/jniLibs/arm64-v8a/libhook_impl.so",
        "modern/jniLibs/arm64-v8a/libmain_hook.so",
        "modern/jniLibs/arm64-v8a/libpatchelf.so",
        "modern/jniLibs/arm64-v8a/libvirglrenderer.so",
        "modern/jniLibs/arm64-v8a/libvortekrenderer.so",
        "modern/jniLibs/arm64-v8a/libvulkan_renderer.so",
        "modern/jniLibs/arm64-v8a/libwinlator.so",
        "modern/jniLibs/arm64-v8a/libwinlator_11.so",
        "modern/jniLibs/arm64-v8a/libxconnectorpatch.so",
        "main/jniLibs/arm64-v8a/libahbimage.so",
        "main/jniLibs/arm64-v8a/libasurface_renderer.so",
        "main/jniLibs/arm64-v8a/libevshim.so",
        "main/jniLibs/arm64-v8a/libgamenative_dns_v4mapped.so",
        "main/jniLibs/arm64-v8a/libgnoverlay.so",
        "main/jniLibs/arm64-v8a/libltdl.so",
        "main/jniLibs/arm64-v8a/libsndfile.so",
    )

    private const val GN_DOWNLOADS = "https://downloads.gamenative.app"
    private val CONTAINER_FILES = mapOf(
        "extras" to "$GN_DOWNLOADS/container_files/extras.tzst",
        "container_pattern_common" to "$GN_DOWNLOADS/container_files/container_pattern_common_20260821.tzst",
        "container_pattern_gamenative" to "$GN_DOWNLOADS/container_files/container_pattern_gamenative.tzst",
        "proton-9.0-x86_64_container_pattern" to "$GN_DOWNLOADS/container_files/proton-9.0-x86_64_container_pattern.tzst",
        "proton-9.0-arm64ec_container_pattern" to "$GN_DOWNLOADS/container_files/proton-9.0-arm64ec_container_pattern.tzst",
    )

    /** What's said while getting ready: what, and how far (0 to 1; none: unknown). */
    fun interface Say {
        fun say(what: String, progress: Float?)
    }

    fun root(context: Context): File = File(context.filesDir, "runtime")
    private fun downloads(context: Context): File = File(root(context), "downloads").apply { mkdirs() }

    /**
     * A file downloaded (once; a partial one goes on where it stopped). A
     * connection that drops is tried again, from where it stopped, for as
     * long as each try gets further ([Retries]).
     */
    fun download(url: String, dest: File, progress: (Float) -> Unit) {
        if (dest.isFile && dest.length() > 0) return
        val part = File(dest.path + ".part")
        val retries = Retries()
        var furthest = if (part.exists()) part.length() else 0L
        while (true) {
            try {
                val have = if (part.exists()) part.length() else 0L
                val c = URL(url).openConnection() as HttpURLConnection
                c.instanceFollowRedirects = true
                c.connectTimeout = 30_000
                c.readTimeout = 60_000
                c.setRequestProperty("User-Agent", "Ichioshi")
                if (have > 0) c.setRequestProperty("Range", "bytes=$have-")
                val code = c.responseCode
                if (code !in 200..299) throw java.io.IOException("$url returned HTTP $code")
                val resumed = code == 206
                val total = (if (resumed) have else 0L) + c.contentLengthLong
                c.inputStream.use { input ->
                    FileOutputStream(part, resumed).use { out ->
                        val buf = ByteArray(1 shl 16)
                        var done = if (resumed) have else 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            done += n
                            if (total > 0) progress(done.toFloat() / total)
                        }
                    }
                }
                if (!part.renameTo(dest)) throw java.io.IOException("couldn't save $dest")
                return
            } catch (e: Exception) {
                if (!Retries.passing(e)) throw e
                val got = if (part.exists()) part.length() else 0L
                val wait = retries.after(got > furthest) ?: throw e
                furthest = maxOf(furthest, got)
                Log.w("IchioshiRuntime", "downloading $url: trying again ${Retries.saidWait(wait)}", e)
                Thread.sleep(wait)
            }
        }
    }

    /** A project's newest release's asset whose name fits (its address, its name). */
    fun githubAsset(repo: String, fits: (String) -> Boolean): Pair<String, String> {
        val c = URL("https://api.github.com/repos/$repo/releases?per_page=10").openConnection() as HttpURLConnection
        c.setRequestProperty("Accept", "application/vnd.github+json")
        c.setRequestProperty("User-Agent", "Ichioshi")
        val text = c.inputStream.bufferedReader().use { it.readText() }
        val releases = JSONArray(text)
        for (i in 0 until releases.length()) {
            val r = releases.getJSONObject(i)
            if (r.optBoolean("prerelease") || r.optBoolean("draft")) continue
            val assets = r.getJSONArray("assets")
            for (j in 0 until assets.length()) {
                val a = assets.getJSONObject(j)
                val name = a.getString("name")
                if (fits(name)) return a.getString("browser_download_url") to name
            }
        }
        throw java.io.IOException("$repo has no release with the files Ichioshi needs")
    }

    /**
     * GameNative's own folder (its package's data, built into some of its
     * libraries: "/data/data/app.gamenative/…") made this app's, in place
     * (the same length: the name padded with slashes, which paths ignore).
     */
    fun ownPaths(file: File, pkg: String) {
        val bytes = file.readBytes()
        var changed = false
        for (root in listOf("/data/data/", "/data/user/0/")) {
            val from = "${root}app.gamenative/".toByteArray()
            if (pkg.length > "app.gamenative".length) return
            val to = (root + pkg + "/".repeat("app.gamenative".length - pkg.length + 1)).toByteArray()
            var i = 0
            while (true) {
                i = indexOf(bytes, from, i)
                if (i < 0) break
                System.arraycopy(to, 0, bytes, i, to.size)
                changed = true
                i += from.size
            }
        }
        if (changed) {
            file.setWritable(true)
            file.writeBytes(bytes)
        }
    }

    private fun indexOf(hay: ByteArray, needle: ByteArray, from: Int): Int {
        outer@ for (i in from..hay.size - needle.size) {
            for (j in needle.indices) if (hay[i + j] != needle[j]) continue@outer
            return i
        }
        return -1
    }

    /** A Wine prefix pattern (the runtime's container manager asks for these). */
    fun containerFile(context: Context, id: String, progress: ProgressCallback?): File? {
        val url = CONTAINER_FILES[id] ?: return null
        val dest = File(downloads(context), "$id.tzst")
        return try {
            download(url, dest) { progress?.onProgress(it) }
            dest
        } catch (e: Exception) {
            Log.e(TAG, "couldn't get $id", e)
            null
        }
    }

    /** A content package (.wcp) installed (once). */
    private fun install(context: Context, manager: ContentsManager, file: File): ContentProfile? {
        var result: ContentProfile? = null
        val done = CountDownLatch(1)
        manager.extraContentFile(Uri.fromFile(file), object : ContentsManager.OnInstallFinishedCallback {
            override fun onFailed(reason: ContentsManager.InstallFailedReason, e: Exception?) {
                // Already there: fine.
                Log.w(TAG, "installing ${file.name}: $reason", e)
                done.countDown()
            }

            override fun onSucceed(profile: ContentProfile) {
                manager.finishInstallContent(profile, object : ContentsManager.OnInstallFinishedCallback {
                    override fun onFailed(reason: ContentsManager.InstallFailedReason, e: Exception?) {
                        Log.w(TAG, "finishing ${file.name}: $reason", e)
                        done.countDown()
                    }

                    override fun onSucceed(profile: ContentProfile) {
                        result = profile
                        done.countDown()
                    }
                })
            }
        })
        done.await()
        manager.syncContents()
        return result
    }

    /** What's ready: the Wine (Proton) to run games with, by its entry name;
     * FEX's and WOWBox64's versions (as installed); the graphics for this
     * phone's GPU, and its Turnip driver as installed (null: the phone's
     * own). */
    class Ready(
        val wine: String,
        val fex: String?,
        val wowbox: String?,
        val graphics: Graphics.Choice,
        val driver: String?,
    )

    /** What's picked to run a game (each empty: automatic). */
    class Picked(val proton: String, val driver: String, val dxvk: String)

    /** GameNative's Proton builds for ARM (arm64ec) one can pick: its
     * content packages on GitHub. (Automatic: 11.0-3.) */
    private val PROTONS = mapOf(
        "proton-11.0-3" to "https://github.com/GameNative/proton-wine/releases/download/proton-11.0-3-20261127/proton-11.0-3-arm64ec.wcp",
        "proton-11.0-2" to "https://github.com/GameNative/proton-wine/releases/download/proton-11.0-2-20261120/proton-11.0-2-arm64ec.wcp",
        "proton-11.0-1" to "https://github.com/GameNative/proton-wine/releases/download/build-p11-20260502-1-sdk35/proton-11.0-1-arm64ec.wcp",
        "proton-10.0-4" to "https://github.com/GameNative/proton-wine/releases/download/build-p10-20260509-sdk35/proton-10.0-4-arm64ec.wcp",
    )
    private const val AUTOMATIC_PROTON = "proton-11.0-3"

    /** A Proton build installed (once): its name as the runtime knows it. */
    private fun proton(context: Context, manager: ContentsManager, id: String, say: Say): String {
        if (id == "proton-9.0") return proton9(context, say)
        // (Entry names are "Proton-proton-11.0-3-arm64ec-1": its type, its
        // version's name, its code.)
        fun installed() = manager.getProfiles(ContentProfile.ContentType.CONTENT_TYPE_PROTON)
            .map { ContentsManager.getEntryName(it) }
            .firstOrNull { it.contains("$id-arm64ec", ignoreCase = true) }
        installed()?.let { return it }
        val url = PROTONS[id] ?: throw java.io.IOException("Proton \"$id\" isn't available")
        val name = "Proton " + id.removePrefix("proton-")
        val file = File(downloads(context), url.substringAfterLast('/'))
        download(url, file) { say.say("Downloading $name…", it) }
        roomFor(context, name, file.length() * 6)
        say.say("Installing $name…", null)
        install(context, manager, file)
        file.delete()
        return installed() ?: throw java.io.IOException("couldn't install $name")
    }

    /** Room on the phone for `what`, unpacked (about `bytes`), or why not. */
    private fun roomFor(context: Context, what: String, bytes: Long) {
        val free = context.filesDir.usableSpace
        if (free < bytes) {
            fun gb(b: Long) = String.format(java.util.Locale.ROOT, "%.1f GB", b / 1e9)
            throw java.io.IOException("$what needs about ${gb(bytes)} of free space, and this phone has ${gb(free)}")
        }
    }

    /** Proton 9.0 (what GameNative's own settings for visual novels used):
     * an archive on GameNative's server, unpacked into the shared Proton
     * folder and linked into the image's opt, as GameNative has it. */
    private fun proton9(context: Context, say: Say): String {
        val name = "proton-9.0-arm64ec"
        val shared = File(ImageFs.getSharedProtonDir(context), name)
        if (!File(shared, "bin").isDirectory) {
            val archive = File(downloads(context), "$name.txz")
            download("$GN_DOWNLOADS/$name.txz", archive) { say.say("Downloading Proton 9.0…", it) }
            roomFor(context, "Proton 9.0", archive.length() * 6)
            say.say("Installing Proton 9.0…", null)
            shared.deleteRecursively()
            shared.mkdirs()
            if (!TarCompressorUtils.extract(TarCompressorUtils.Type.XZ, archive, shared)) {
                throw java.io.IOException("couldn't unpack Proton 9.0")
            }
            archive.delete()
        }
        val opt = File(ImageFs.find(context).rootDir, "opt/$name")
        if (!opt.exists()) {
            opt.parentFile?.mkdirs()
            java.nio.file.Files.deleteIfExists(opt.toPath())
            java.nio.file.Files.createSymbolicLink(opt.toPath(), shared.toPath())
        }
        return name
    }

    /** Everything the runtime needs, here (downloaded and unpacked as needed). */
    fun ensure(context: Context, picked: Picked, say: Say): Ready {
        NativeLibs.setDir(context)
        val libs = File(NativeLibs.dir(context)).apply { mkdirs() }
        val pathsStamp = File(libs, ".own-paths")
        if (!pathsStamp.exists()) {
            libs.listFiles()?.filter { it.name.endsWith(".so") }?.forEach {
                ownPaths(it, context.packageName)
                it.setReadOnly()
            }
            pathsStamp.writeText("1")
        }
        for ((i, path) in NATIVE_LIBS.withIndex()) {
            val dest = File(libs, path.substringAfterLast('/'))
            say.say("Downloading the runtime's libraries (${i + 1} of ${NATIVE_LIBS.size})…", null)
            download("$GN_RAW/$path", dest) {}
            ownPaths(dest, context.packageName)
            // (Read-only: Android 14 and later won't load it otherwise.)
            dest.setReadOnly()
        }

        // The Linux image (with Android's libc) the games' Wine runs in.
        val imageFs = ImageFs.find(context)
        val stamp = File(imageFs.rootDir, ".ichioshi-image")
        if (!stamp.exists()) {
            val image = File(downloads(context), "imagefs_bionic.txz")
            download("$GN_DOWNLOADS/imagefs_bionic.txz", image) { say.say("Downloading the runtime's system…", it) }
            say.say("Unpacking the runtime's system…", null)
            imageFs.rootDir.mkdirs()
            if (!TarCompressorUtils.extract(TarCompressorUtils.Type.XZ, image, imageFs.rootDir)) {
                throw java.io.IOException("couldn't unpack the runtime's system")
            }
            stamp.writeText("1")
            image.delete()
        }
        containerFile(context, "extras", null)?.let { extras ->
            val extrasStamp = File(imageFs.rootDir, ".ichioshi-extras")
            if (!extrasStamp.exists()) {
                say.say("Unpacking the runtime's extras…", null)
                TarCompressorUtils.extract(TarCompressorUtils.Type.ZSTD, extras, imageFs.rootDir)
                extrasStamp.writeText("1")
            }
        }

        val manager = ContentsManager(context)
        manager.syncContents()
        fun component(repo: String, what: String, fits: (String) -> Boolean): ContentProfile? {
            // Installed already: GitHub isn't asked again (it allows a phone
            // only 60 questions an hour).
            val installed = File(root(context), ".repo-" + repo.replace('/', '_'))
            if (installed.exists()) return null
            val (url, name) = githubAsset(repo, fits)
            val file = File(downloads(context), name)
            val stamp = File(root(context), ".installed-$name")
            if (stamp.exists()) {
                installed.writeText(name)
                return null
            }
            download(url, file) { say.say("Downloading $what…", it) }
            say.say("Installing $what…", null)
            val profile = install(context, manager, file)
            stamp.writeText(profile?.verName ?: "")
            installed.writeText(name)
            file.delete()
            return profile
        }
        component("GameNative/FEX", "FEX (the x86 emulator)") { it.endsWith(".wcp") }
        // (32-bit games' x86 emulator, alongside FEX.)
        component("Arihany/WinlatorWCPHub", "WOWBox64") { it == "wowbox64-0.4.2.wcp" }

        // Graphics for this phone's GPU, as GameNative chooses them (the
        // driver and DXVK as picked, if they are).
        val gpu = Graphics.renderer(context)
        val auto = Graphics.choose(gpu)
        val graphics = auto.copy(
            driver = when (picked.driver) {
                "" -> auto.driver
                "system" -> null
                else -> picked.driver
            },
            dxvk = picked.dxvk.ifEmpty { auto.dxvk },
        )
        Log.i("IchioshiGame", "GPU \"$gpu\": $graphics")
        val driver = graphics.driver?.let { Graphics.driver(context, it, say) }

        manager.syncContents()
        val fex = manager.getProfiles(ContentProfile.ContentType.CONTENT_TYPE_FEXCORE).firstOrNull()?.verName
        val wowbox = manager.getProfiles(ContentProfile.ContentType.CONTENT_TYPE_WOWBOX64).firstOrNull()?.verName
        val wine = proton(context, manager, picked.proton.ifEmpty { AUTOMATIC_PROTON }, say)
        return Ready(wine, fex, wowbox, graphics, driver)
    }
}
