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
 * (so it's signed in to once): its 64-bit client, installed and kept up to
 * date by Ichioshi from Valve's own list of its packages (Steam's updater,
 * on a phone, keeps to its last 32-bit client, whose browser doesn't start;
 * so it's turned off), each game downloaded through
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
    /** Valve's list of the 64-bit client's packages, and where they are. */
    private const val CLIENT_HOST = "https://client-update.steamstatic.com/"
    private const val CLIENT_LIST = "steam_client_win64"

    /** Steam's program, as Windows sees it. */
    const val STEAM_EXE = "C:\\Program Files (x86)\\Steam\\steam.exe"

    /** Ichioshi's sign-in's helper, what it's given, and where Steam keeps a remembered sign-in. */
    private const val LOGIN_EXE = "C:\\ichioshi\\steam-login.exe"
    private const val LOGIN_IN = "C:\\ichioshi\\steam-login.txt"
    private const val LOCAL_VDF = "C:\\users\\xuser\\AppData\\Local\\Steam\\local.vdf"

    /** Ichioshi's scripts in the prefix (no spaces in their path: WinHandler's exec splits at the first). */
    const val RUN_BAT = "C:\\ichioshi\\steam-run.bat"
    const val SHUTDOWN_BAT = "C:\\ichioshi\\steam-shutdown.bat"
    /** Steam closed at once (stuck, it ignores -shutdown); steam-run.bat then starts it again, while steam-again is there. */
    const val KILL_BAT = "C:\\ichioshi\\steam-kill.bat"
    private const val AGAIN = "C:\\ichioshi\\steam-again"

    /**
     * Steam's browser (its windows are pages) drawn without the GPU, in
     * one process, unsandboxed: as it runs under Wine elsewhere.
     */
    private const val FLAGS = "-silent -cef-disable-gpu -cef-disable-gpu-compositing -cef-in-process-gpu -cef-disable-d3d11 -no-cef-sandbox"

    fun driveC(container: Container) = File(container.rootDir, ".wine/drive_c")

    fun steamDir(container: Container) = File(driveC(container), "Program Files (x86)/Steam")

    /** Steam's 64-bit client is there (its steam.exe an x64 program). */
    fun installed(container: Container): Boolean {
        val exe = File(steamDir(container), "steam.exe")
        if (!exe.isFile) return false
        return try {
            java.io.RandomAccessFile(exe, "r").use { r ->
                r.seek(0x3c)
                val pe = Integer.reverseBytes(r.readInt()).toLong()
                r.seek(pe + 4)
                // (IMAGE_FILE_MACHINE_AMD64, little-endian.)
                java.lang.Short.reverseBytes(r.readShort()).toInt() and 0xffff == 0x8664
            }
        } catch (e: Exception) {
            false
        }
    }

    /**
     * Made ready before Wine starts: Steam's installer (the first time), the
     * game in its library, and the scripts that start and stop it.
     */
    fun prepare(ctx: Context, container: Container, appId: Int, gameDir: File, say: (String, Float?) -> Unit) {
        restoreSteamLibraries(gameDir)
        val ours = File(driveC(container), "ichioshi").apply { mkdirs() }
        File(ours, "SteamSetup.exe").delete()
        client(ctx, container, say)
        say("Putting the game in Steam's library…", null)
        link(ctx, container, appId, gameDir)
        passSignIn(ctx, container)
        serviceOff(container)
        File(ours, "steam-run.bat").writeText(
            listOf(
                "@echo off",
                // (Ichioshi's sign-in, protected as Steam keeps it, first.)
                "if exist $LOGIN_IN $LOGIN_EXE $LOGIN_IN \"$LOCAL_VDF\"",
                "if exist $AGAIN del $AGAIN",
                "\"$STEAM_EXE\" $FLAGS -applaunch %1",
                // (Steam closed for Ichioshi to start it again, without
                // the game: it then uploads what it didn't after it.)
                ":again",
                "if not exist $AGAIN exit /b",
                "del $AGAIN",
                "timeout /t 3 /nobreak >nul",
                "\"$STEAM_EXE\" $FLAGS",
                "goto again",
                "",
            ).joinToString("\r\n"),
        )
        File(ours, "steam-shutdown.bat").writeText("@echo off\r\n\"$STEAM_EXE\" -shutdown\r\n")
        File(ours, "steam-kill.bat").writeText(
            listOf(
                "@echo off",
                "taskkill /f /im steam.exe",
                "taskkill /f /im gameoverlayui64.exe",
                "taskkill /f /im steamwebhelper.exe",
                "",
            ).joinToString("\r\n"),
        )
    }

    /**
     * Steam's 64-bit client, as Valve's list of its packages says: the
     * packages new or changed since (by their SHA-256) downloaded, checked
     * and unpacked into Steam's folder; Steam's own updater turned off
     * (steam.cfg). Offline with it installed: as it is.
     */
    private fun client(ctx: Context, container: Container, say: (String, Float?) -> Unit) {
        val steam = steamDir(container).apply { mkdirs() }
        val packageDir = File(steam, "package").apply { mkdirs() }
        val kept = File(packageDir, "ichioshi-installed.json")
        val had = try {
            JSONObject(kept.readText())
        } catch (e: Exception) {
            JSONObject()
        }
        val listText = try {
            say("Checking Steam's client…", null)
            fetchText(CLIENT_HOST + CLIENT_LIST)
        } catch (e: Exception) {
            if (installed(container)) {
                Log.w(TAG, "Steam's client list (offline?): as it is", e)
                browserStack(steam)
                return
            }
            throw java.io.IOException("Couldn't get Steam's client from Valve: ${e.message}", e)
        }
        val list = clientPackages(listText)
        if (list.isEmpty()) throw java.io.IOException("Valve's list of Steam's packages was empty")
        // (Those not put in, or changed since; all of them over a 32-bit
        // client from before.)
        val wanted = list.filter { (name, p) -> !installed(container) || had.optString(name) != p.sha2 }
        val total = wanted.sumOf { it.second.size }.coerceAtLeast(1)
        var done = 0L
        val first = !installed(container)
        val what = if (first) "Getting Steam (the first time)" else "Updating Steam"
        val cache = File(ctx.cacheDir, "steam-client").apply { mkdirs() }
        for ((name, p) in wanted) {
            val zip = File(cache, p.file)
            say("$what: ${done / 1_048_576} of ${total / 1_048_576} MB…", done.toFloat() / total)
            download(CLIENT_HOST + p.file, zip) { f -> f?.let { say("$what: ${(done + (it * p.size).toLong()) / 1_048_576} of ${total / 1_048_576} MB…", (done + it * p.size) / total) } }
            val sha = java.security.MessageDigest.getInstance("SHA-256").let { md ->
                zip.inputStream().use { input ->
                    val buf = ByteArray(1 shl 16)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        md.update(buf, 0, n)
                    }
                }
                md.digest().joinToString("") { "%02x".format(it) }
            }
            if (sha != p.sha2) {
                zip.delete()
                throw java.io.IOException("Steam's package $name didn't download right (its checksum)")
            }
            say("$what: unpacking…", done.toFloat() / total)
            if (unzip(zip, steam) == 0) {
                zip.delete()
                throw java.io.IOException("Steam's package $name had nothing in it Ichioshi could unpack")
            }
            zip.delete()
            had.put(name, p.sha2)
            kept.writeText(had.toString())
            done += p.size
        }
        File(packageDir, "$CLIENT_LIST.manifest").writeText(listText)
        browserStack(steam)
        // (Steam's updater, on a phone, keeps to its 32-bit client: off.)
        File(steam, "steam.cfg").writeText("BootStrapperInhibitAll=enable\r\nBootStrapperForceSelfUpdate=disable\r\n")
        if (wanted.isNotEmpty()) Log.i(TAG, "Steam's 64-bit client: ${wanted.size} packages put in (${total / 1_048_576} MB)")
    }

    /**
     * Steam's browser's main thread given 16 MB of stack, not its 1 MB: run
     * through the x64 emulator (FEX, which runs on the same stack) it ran
     * out right after making Steam's window ("stack overflow" in its main
     * thread), and Steam waited for it forever.
     */
    private fun browserStack(steam: File) {
        val helper = File(steam, "bin/cef/cef.win64/steamwebhelper.exe")
        if (!helper.isFile) return
        try {
            if (raiseStackReserve(helper, 16L shl 20)) Log.i(TAG, "Steam's browser: its stack raised to 16 MB")
        } catch (e: Exception) {
            Log.w(TAG, "Steam's browser's stack", e)
        }
    }

    /**
     * A Windows program's main thread's stack (its header's
     * SizeOfStackReserve) raised to at least `bytes`: whether it was.
     */
    fun raiseStackReserve(exe: File, bytes: Long): Boolean {
        java.io.RandomAccessFile(exe, "rw").use { r ->
            fun u16(at: Long): Int { r.seek(at); return java.lang.Short.reverseBytes(r.readShort()).toInt() and 0xffff }
            fun u32(at: Long): Long { r.seek(at); return Integer.reverseBytes(r.readInt()).toLong() and 0xffffffffL }
            val pe = u32(0x3c)
            if (u32(pe) != 0x4550L) return false // "PE\0\0"
            val opt = pe + 24
            val at = opt + 72
            return when (u16(opt)) {
                // PE32+ (64-bit): 8 bytes.
                0x20b -> {
                    r.seek(at)
                    val now = java.lang.Long.reverseBytes(r.readLong())
                    if (now >= bytes) return false
                    r.seek(at)
                    r.writeLong(java.lang.Long.reverseBytes(bytes))
                    true
                }
                // PE32: 4 bytes.
                0x10b -> {
                    if (u32(at) >= bytes) return false
                    r.seek(at)
                    r.writeInt(Integer.reverseBytes(bytes.toInt()))
                    true
                }
                else -> false
            }
        }
    }

    /** A package of Steam's client: its zip, its size, its SHA-256. */
    data class ClientPackage(val file: String, val size: Long, val sha2: String)

    /**
     * Valve's list of the client's packages (KeyValues text): each package's
     * own zip (a block's "file", "size", "sha2"; not its regions' variants
     * nested in it).
     */
    fun clientPackages(text: String): List<Pair<String, ClientPackage>> {
        // (Its tokens: a quoted string, or a brace: null.)
        val tokens: List<String?> = Regex("\"((?:[^\"\\\\]|\\\\.)*)\"|[{}]").findAll(text)
            .map { m -> m.groups[1]?.value }
            .toList()
        var i = 0
        /** A block's own values, past its "{" (nested blocks read and left out), to its "}". */
        fun block(): Map<String, Any> {
            val out = mutableMapOf<String, Any>()
            while (i < tokens.size) {
                val key = tokens[i++] ?: return out
                if (i >= tokens.size) break
                val v = tokens[i++]
                out[key] = v ?: block()
            }
            return out
        }
        // (The first block: "win64" { … }.)
        while (i < tokens.size && tokens[i] != null) i++
        if (i >= tokens.size) return emptyList()
        i++
        return block().mapNotNull { (name, v) ->
            val p = v as? Map<*, *> ?: return@mapNotNull null
            val file = p["file"] as? String ?: return@mapNotNull null
            name to ClientPackage(file, (p["size"] as? String)?.toLongOrNull() ?: 0L, p["sha2"] as? String ?: "")
        }
    }

    /**
     * A zip's files unpacked under `to` (none outside it): how many. (Steam's
     * have a header of Valve's before the zip's first entry: skipped.)
     */
    fun unzip(zip: File, to: File): Int {
        val root = to.canonicalPath
        val input = java.io.BufferedInputStream(zip.inputStream(), 1 shl 16)
        input.mark(1 shl 16)
        val head = ByteArray(1 shl 16)
        var got = 0
        while (got < head.size) {
            val n = input.read(head, got, head.size - got)
            if (n < 0) break
            got += n
        }
        val start = (0..got - 4).firstOrNull { i ->
            head[i] == 'P'.code.toByte() && head[i + 1] == 'K'.code.toByte() && head[i + 2] == 3.toByte() && head[i + 3] == 4.toByte()
        } ?: 0
        input.reset()
        input.skip(start.toLong())
        var count = 0
        java.util.zip.ZipInputStream(input).use { z ->
            while (true) {
                val e = z.nextEntry ?: break
                val name = e.name.replace('\\', '/')
                val out = File(to, name)
                if (!out.canonicalPath.startsWith(root)) continue
                if (e.isDirectory || name.endsWith("/")) {
                    out.mkdirs()
                    continue
                }
                out.parentFile?.mkdirs()
                out.outputStream().use { z.copyTo(it) }
                count++
            }
        }
        return count
    }

    private fun fetchText(url: String): String {
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 30_000
        c.readTimeout = 60_000
        try {
            if (c.responseCode !in 200..299) throw java.io.IOException("Valve's server answered ${c.responseCode}")
            return c.inputStream.bufferedReader().readText()
        } finally {
            c.disconnect()
        }
    }

    /** A file from the web, with how far along it is (0..1, when its size is said). */
    private fun download(url: String, to: File, progress: (Float?) -> Unit) {
        val part = File(to.parentFile, to.name + ".part")
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 30_000
        c.readTimeout = 60_000
        try {
            if (c.responseCode !in 200..299) throw java.io.IOException("Valve's server answered ${c.responseCode}")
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
        if (!part.renameTo(to)) throw java.io.IOException("couldn't keep ${to.name}")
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

    /**
     * Ichioshi's Steam sign-in passed to Steam's client, so it signs itself
     * in: the account in its list (config/loginusers.vdf, remembered, the
     * last; config.vdf's Accounts), signed in automatically (the registry),
     * and its refresh token, kept as Steam keeps a remembered sign-in
     * (local.vdf's ConnectCache, protected with Wine's own data protection:
     * by steam-login.exe, just before Steam starts). Again only when
     * Ichioshi's token has changed (Steam keeps its own up to date after).
     */
    private fun passSignIn(ctx: Context, container: Container) {
        val (account, token) = SteamPhone.signedIn(ctx) ?: return
        val id = steamIdOf(token) ?: return
        val stamp = java.security.MessageDigest.getInstance("SHA-256").digest(token.toByteArray())
            .joinToString("") { "%02x".format(it) }
        val c = driveC(container)
        val local = File(c, "users/xuser/AppData/Local/Steam/local.vdf")
        if (container.getExtra("ichioshiSteamSignIn") == stamp && local.isFile) return
        try {
            local.parentFile?.mkdirs()
            val ours = File(c, "ichioshi").apply { mkdirs() }
            ctx.assets.open("steam/steam-login.exe").use { input ->
                File(ours, "steam-login.exe").outputStream().use { input.copyTo(it) }
            }
            val crc = java.util.zip.CRC32().apply { update(account.toByteArray()) }.value
            File(ours, "steam-login.txt").apply {
                writeText("$account\n$token\n${java.lang.Long.toHexString(crc)}1\n")
                setReadable(false, false)
                setReadable(true, true)
            }
            val config = File(steamDir(container), "config").apply { mkdirs() }
            val now = System.currentTimeMillis() / 1000
            File(config, "loginusers.vdf").writeText(
                "\"users\"\n{\n\t\"$id\"\n\t{\n" +
                    "\t\t\"AccountName\"\t\t\"$account\"\n\t\t\"PersonaName\"\t\t\"$account\"\n" +
                    "\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"WantsOfflineMode\"\t\t\"0\"\n" +
                    "\t\t\"SkipOfflineModeWarning\"\t\t\"0\"\n\t\t\"AllowAutoLogin\"\t\t\"1\"\n" +
                    "\t\t\"MostRecent\"\t\t\"1\"\n\t\t\"Timestamp\"\t\t\"$now\"\n\t}\n}\n",
            )
            accountInConfig(File(config, "config.vdf"), account, id)
            File(container.rootDir, ".wine/user.reg").takeIf { it.isFile }?.let { reg ->
                com.winlator.core.WineRegistryEditor(reg).use { r ->
                    r.setCreateKeyIfNotExist(true)
                    r.setStringValue("Software\\Valve\\Steam", "AutoLoginUser", account)
                    r.setDwordValue("Software\\Valve\\Steam", "RememberPassword", 1)
                }
            }
            container.putExtra("ichioshiSteamSignIn", stamp)
            container.saveData()
            Log.i(TAG, "Steam's client: Ichioshi's sign-in passed on")
        } catch (e: Exception) {
            Log.w(TAG, "passing the sign-in to Steam's client", e)
        }
    }

    /**
     * Steam's Windows service ("Steam Client Service": 32-bit, run by Wine's
     * service manager) turned off. In Wine it never works (it can't load its
     * own DLL: "Failed to load Steam Service (GLE 126)" in its log), and the
     * stub left running crashed when a game ended, Steam's client stalling
     * on it after: it never saw the game end (no Steam Cloud upload) and
     * never shut down. Steam runs as administrator in Wine: it doesn't need
     * it (it runs without it when there's none).
     */
    private fun serviceOff(container: Container) {
        val reg = File(container.rootDir, ".wine/system.reg").takeIf { it.isFile } ?: return
        try {
            com.winlator.core.WineRegistryEditor(reg).use { r ->
                val key = "System\\ControlSet001\\Services\\Steam Client Service"
                val start = r.getDwordValue(key, "Start") ?: return
                if (start != 4) {
                    r.setDwordValue(key, "Start", 4)
                    Log.i(TAG, "Steam's Windows service: off (it was $start)")
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "turning Steam's Windows service off", e)
        }
    }

    /** A Steam refresh token's account (its JWT's "sub", a SteamID). */
    fun steamIdOf(token: String): String? = try {
        val payload = token.split('.').getOrNull(1) ?: return null
        val json = String(android.util.Base64.decode(payload, android.util.Base64.URL_SAFE or android.util.Base64.NO_PADDING or android.util.Base64.NO_WRAP))
        JSONObject(json).optString("sub").takeIf { it.isNotEmpty() }
    } catch (e: Exception) {
        null
    }

    /**
     * Steam's config.vdf with the account in its Accounts (its name and
     * SteamID), the rest of it as Steam left it; made, when there's none.
     */
    private fun accountInConfig(file: File, account: String, id: String) {
        val entry = "\t\t\t\t\t\"$account\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"SteamID\"\t\t\"$id\"\n\t\t\t\t\t}\n"
        if (!file.isFile) {
            file.writeText(
                "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n" +
                    "\t\t\t\t\"Accounts\"\n\t\t\t\t{\n$entry\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
            )
            return
        }
        val text = file.readText()
        if (Regex("\"" + Regex.escape(account) + "\"\\s*\\{\\s*\"SteamID\"\\s*\"" + id + "\"").containsMatchIn(text)) return
        val accounts = Regex("\"Accounts\"\\s*\\{\\s*\\n").find(text)
        val out = if (accounts != null) {
            text.substring(0, accounts.range.last + 1) + entry + text.substring(accounts.range.last + 1)
        } else {
            val steam = Regex("\"Steam\"\\s*\\{\\s*\\n").find(text) ?: return
            text.substring(0, steam.range.last + 1) + "\t\t\t\t\"Accounts\"\n\t\t\t\t{\n$entry\t\t\t\t}\n" + text.substring(steam.range.last + 1)
        }
        file.writeText(out)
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
