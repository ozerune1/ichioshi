package app.ichioshi.games

import android.content.Context
import android.util.Log
import com.winlator.container.Container
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.nio.file.Files

/**
 * Steam's own Windows client, in one Wine prefix shared by every Steam game
 * (so it's signed in to once): installed from Valve the first time
 * (SteamSetup.exe, which then updates itself), each game downloaded through
 * Ichioshi linked into its library (steamapps/common/<its folder>, with
 * Steam's manifest of what's installed), and started by it (-applaunch).
 * Steam's own checks (its DRM too), playtime and cloud saves are then
 * Steam's. After the game, Steam is asked to shut down (-shutdown), which
 * finishes its cloud sync first.
 */
object SteamWindows {
    private const val TAG = "IchioshiSteam"

    /** The shared prefix's container id (after "ichioshi-"). */
    const val CONTAINER = "steam"
    private const val SETUP_URL = "https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe"

    /** Steam's program, as Windows sees it. */
    const val STEAM_EXE = "C:\\Program Files (x86)\\Steam\\steam.exe"

    /** Ichioshi's scripts in the prefix (no spaces in their path: WinHandler's exec splits at the first). */
    const val RUN_BAT = "C:\\ichioshi\\steam-run.bat"
    const val SHUTDOWN_BAT = "C:\\ichioshi\\steam-shutdown.bat"

    /**
     * Steam's browser (its windows are pages) drawn without the GPU, in
     * one process, unsandboxed: as it runs under Wine elsewhere.
     */
    private const val FLAGS = "-silent -cef-disable-gpu -cef-disable-gpu-compositing -cef-in-process-gpu -cef-disable-d3d11 -no-cef-sandbox"

    fun driveC(container: Container) = File(container.rootDir, ".wine/drive_c")

    fun steamDir(container: Container) = File(driveC(container), "Program Files (x86)/Steam")

    fun installed(container: Container) = File(steamDir(container), "steam.exe").isFile

    /**
     * Made ready before Wine starts: Steam's installer (the first time), the
     * game in its library, and the scripts that start and stop it.
     */
    fun prepare(ctx: Context, container: Container, appId: Int, gameDir: File, say: (String, Float?) -> Unit) {
        restoreSteamLibraries(gameDir)
        val ours = File(driveC(container), "ichioshi").apply { mkdirs() }
        if (!installed(container)) {
            val setup = File(ours, "SteamSetup.exe")
            if (!setup.isFile || setup.length() == 0L) {
                say("Getting Steam (the first time)…", null)
                download(SETUP_URL, setup) { f -> say("Getting Steam (the first time)…", f) }
            }
        }
        say("Putting the game in Steam's library…", null)
        link(ctx, container, appId, gameDir)
        File(ours, "steam-run.bat").writeText(
            listOf(
                "@echo off",
                "if not exist \"$STEAM_EXE\" C:\\ichioshi\\SteamSetup.exe /S",
                "\"$STEAM_EXE\" $FLAGS -applaunch %1",
                "",
            ).joinToString("\r\n"),
        )
        File(ours, "steam-shutdown.bat").writeText("@echo off\r\n\"$STEAM_EXE\" -shutdown\r\n")
    }

    /** A file from the web, with how far along it is (0..1, when its size is said). */
    private fun download(url: String, to: File, progress: (Float?) -> Unit) {
        val part = File(to.parentFile, to.name + ".part")
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 30_000
        c.readTimeout = 60_000
        try {
            if (c.responseCode !in 200..299) throw java.io.IOException("Valve's server answered ${c.responseCode} for Steam's installer")
            val total = c.contentLengthLong
            var got = 0L
            c.inputStream.use { input ->
                part.outputStream().use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        got += n
                        progress(if (total > 0) got.toFloat() / total else null)
                    }
                }
            }
        } finally {
            c.disconnect()
        }
        if (!part.renameTo(to)) throw java.io.IOException("couldn't keep Steam's installer")
    }

    /**
     * The game's folder linked into Steam's library as the folder Steam
     * knows it by, and Steam's manifest of it written (when it isn't there
     * yet, or Ichioshi downloaded the game since: Steam keeps its own up to
     * date after).
     */
    private fun link(ctx: Context, container: Container, appId: Int, gameDir: File) {
        val steamapps = File(steamDir(container), "steamapps").apply { mkdirs() }
        val saved = File(ctx.filesDir, "steam-apps/$appId.json")
        val info = try {
            SteamPhone.appInfo(ctx, appId)?.also { saved.parentFile?.mkdirs(); saved.writeText(toJson(it).toString()) }
        } catch (e: Exception) {
            Log.w(TAG, "app $appId's details from Steam", e)
            null
        } ?: saved.takeIf { it.isFile }?.let { fromJson(JSONObject(it.readText())) }
            ?: throw java.io.IOException("Couldn't ask Steam about the game: connect to the internet and try again")
        val common = File(steamapps, "common").apply { mkdirs() }
        val linkFile = File(common, info.installDir)
        val path = linkFile.toPath()
        if (Files.isSymbolicLink(path)) {
            if (Files.readSymbolicLink(path).toString() != gameDir.path) {
                Files.delete(path)
                Files.createSymbolicLink(path, gameDir.toPath())
            }
        } else if (linkFile.exists()) {
            Log.i(TAG, "app $appId: Steam's library has its own copy at ${linkFile.path}; left as it is")
        } else {
            Files.createSymbolicLink(path, gameDir.toPath())
        }
        val manifest = File(steamapps, "appmanifest_$appId.acf")
        val depotConfig = File(gameDir, ".DepotDownloader/depot.config")
        if (!manifest.isFile || (depotConfig.isFile && depotConfig.lastModified() > manifest.lastModified())) {
            manifest.writeText(acf(appId, info, installedManifests(depotConfig)))
            Log.i(TAG, "app $appId: Steam's manifest written (folder \"${info.installDir}\", build ${info.buildId})")
        }
    }

    /** JavaSteam's record of the depots it installed: {"installedManifestIDs": {depot: manifest}}. */
    private fun installedManifests(depotConfig: File): Map<Int, Long> = try {
        val ids = JSONObject(depotConfig.readText()).optJSONObject("installedManifestIDs") ?: JSONObject()
        ids.keys().asSequence().mapNotNull { k -> k.toIntOrNull()?.let { it to ids.getLong(k) } }.toMap()
    } catch (e: Exception) {
        emptyMap()
    }

    /**
     * Steam's manifest of an installed game. Its build is the public one
     * when every depot installed is that build's; otherwise none ("0"), and
     * marked as needing an update, so Steam brings it up to date.
     */
    fun acf(appId: Int, info: SteamPhone.AppInfo, installed: Map<Int, Long>): String {
        val depots = if (installed.isNotEmpty()) installed.keys.filter { it in info.manifests } else info.manifests.keys.toList()
        val current = installed.isEmpty() || installed.all { (d, m) -> info.manifests[d]?.first == m }
        fun q(s: String) = "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\""
        val size = depots.sumOf { info.manifests[it]?.second ?: 0L }
        val b = StringBuilder()
        b.append("\"AppState\"\n{\n")
        fun kv(k: String, v: String, indent: String = "\t") = b.append(indent).append(q(k)).append("\t\t").append(q(v)).append('\n')
        kv("appid", appId.toString())
        kv("Universe", "1")
        kv("name", info.name)
        kv("StateFlags", if (current) "4" else "6")
        kv("installdir", info.installDir)
        kv("LastUpdated", (System.currentTimeMillis() / 1000).toString())
        kv("SizeOnDisk", size.toString())
        kv("StagingSize", "0")
        kv("buildid", if (current) info.buildId else "0")
        kv("LastOwner", info.owner.toString())
        kv("AutoUpdateBehavior", "0")
        kv("AllowOtherDownloadsWhileRunning", "0")
        kv("ScheduledAutoUpdate", "0")
        b.append("\t\"InstalledDepots\"\n\t{\n")
        for (d in depots) {
            val manifest = installed[d] ?: info.manifests[d]?.first ?: continue
            b.append("\t\t").append(q(d.toString())).append("\n\t\t{\n")
            kv("manifest", manifest.toString(), "\t\t\t")
            kv("size", (info.manifests[d]?.second ?: 0L).toString(), "\t\t\t")
            b.append("\t\t}\n")
        }
        b.append("\t}\n")
        b.append("\t\"UserConfig\"\n\t{\n")
        kv("language", "english", "\t\t")
        b.append("\t}\n")
        b.append("\t\"MountedConfig\"\n\t{\n")
        kv("language", "english", "\t\t")
        b.append("\t}\n")
        b.append("}\n")
        return b.toString()
    }

    private fun toJson(i: SteamPhone.AppInfo) = JSONObject()
        .put("name", i.name)
        .put("installDir", i.installDir)
        .put("buildId", i.buildId)
        .put("owner", i.owner)
        .put("manifests", JSONObject().apply { i.manifests.forEach { (d, m) -> put(d.toString(), JSONObject().put("gid", m.first).put("size", m.second)) } })

    private fun fromJson(o: JSONObject): SteamPhone.AppInfo {
        val m = o.optJSONObject("manifests") ?: JSONObject()
        return SteamPhone.AppInfo(
            name = o.optString("name"),
            installDir = o.getString("installDir"),
            buildId = o.optString("buildId"),
            manifests = m.keys().asSequence().mapNotNull { k ->
                val d = k.toIntOrNull() ?: return@mapNotNull null
                val v = m.getJSONObject(k)
                d to (v.getLong("gid") to v.optLong("size"))
            }.toMap(),
            owner = o.optLong("owner"),
        )
    }

    /**
     * A game's own Steam libraries back, where an earlier Ichioshi put
     * Goldberg's in their place (theirs kept beside as
     * "<name>.ichioshi-orig"), and Goldberg's settings folder gone.
     */
    fun restoreSteamLibraries(gameDir: File) {
        gameDir.walkTopDown().filter { it.isFile && it.name.endsWith(".ichioshi-orig") }.toList().forEach { orig ->
            val api = File(orig.parentFile, orig.name.removeSuffix(".ichioshi-orig"))
            if (api.exists() && !api.delete()) return@forEach
            if (orig.renameTo(api)) {
                Log.i(TAG, "${api.name} in ${api.parentFile?.name}: the game's own again")
                File(api.parentFile, "steam_settings").takeIf { it.isDirectory }?.deleteRecursively()
            }
        }
    }
}
