package app.ichioshi.games

import android.content.Context
import android.util.Log
import `in`.dragonbra.javasteam.depotdownloader.DepotDownloader
import `in`.dragonbra.javasteam.depotdownloader.IDownloadListener
import `in`.dragonbra.javasteam.depotdownloader.data.AppItem
import `in`.dragonbra.javasteam.depotdownloader.data.DownloadItem
import `in`.dragonbra.javasteam.enums.EResult
import `in`.dragonbra.javasteam.steam.authentication.AuthSessionDetails
import `in`.dragonbra.javasteam.steam.authentication.IAuthenticator
import `in`.dragonbra.javasteam.steam.handlers.steamapps.License
import `in`.dragonbra.javasteam.steam.handlers.steamapps.PICSRequest
import `in`.dragonbra.javasteam.steam.handlers.steamapps.SteamApps
import `in`.dragonbra.javasteam.steam.handlers.steamapps.callback.LicenseListCallback
import `in`.dragonbra.javasteam.steam.handlers.steamuser.LogOnDetails
import `in`.dragonbra.javasteam.steam.handlers.steamuser.SteamUser
import `in`.dragonbra.javasteam.steam.handlers.steamuser.callback.LoggedOffCallback
import `in`.dragonbra.javasteam.steam.handlers.steamuser.callback.LoggedOnCallback
import `in`.dragonbra.javasteam.steam.steamclient.SteamClient
import `in`.dragonbra.javasteam.steam.steamclient.callbackmgr.CallbackManager
import `in`.dragonbra.javasteam.steam.steamclient.callbacks.ConnectedCallback
import `in`.dragonbra.javasteam.steam.steamclient.callbacks.DisconnectedCallback
import kotlinx.coroutines.Job
import java.io.File
import java.io.IOException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * Steam on the phone, without Steam's app: signing in to your account (your
 * password, then Steam Guard: a code, or approving it in the Steam app),
 * your licences (the games you own), a game's launch settings, and its
 * files downloaded from Steam's servers (through JavaSteam, MIT). A game's
 * Steam library is swapped for Goldberg's (gbe_fork, LGPL-3.0), so it
 * starts without Steam's client running. Only the sign-in's refresh token
 * is kept (in the app's own settings), never the password.
 */
object SteamPhone {
    private const val TAG = "IchioshiSteam"
    private const val PREFS = "ichioshi-steam"


    @Volatile private var client: SteamClient? = null
    @Volatile private var licenses: List<License> = emptyList()
    private var connected = CompletableFuture<Unit>()
    private var loggedOn = CompletableFuture<EResult>()
    private var licensed = CompletableFuture<Unit>()
    private val lock = Any()

    init {
        // Android has a cut-down Bouncy Castle of its own under "BC" (SHA-1
        // and more taken out of it since Android 9), and JavaSteam asks for
        // "BC"'s by name (its downloads: "no such algorithm: SHA-1 for
        // provider BC"): the whole one goes in its place. (Added last, so
        // nothing else that asks without naming it gets it first.)
        java.security.Security.removeProvider("BC")
        java.security.Security.addProvider(org.bouncycastle.jce.provider.BouncyCastleProvider())
        val sha1 = runCatching { java.security.MessageDigest.getInstance("SHA-1", "BC").algorithm }
        android.util.Log.i(TAG, "crypto: ${sha1.getOrElse { "no SHA-1 from BC: $it" }}")
    }

    private fun prefs(c: Context) = c.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** The account signed in on this phone (none: not signed in). */
    fun account(c: Context): String? = prefs(c).getString("account", null)

    /** Connected to Steam (once; again if it dropped). */
    private fun connect(): SteamClient {
        synchronized(lock) {
            client?.let { if (it.isConnected) return it }
            val c = SteamClient()
            val m = CallbackManager(c)
            val wasConnected = CompletableFuture<Unit>()
            connected = wasConnected
            m.subscribe(ConnectedCallback::class.java) { wasConnected.complete(Unit) }
            m.subscribe(DisconnectedCallback::class.java) {
                wasConnected.completeExceptionally(IOException("Steam disconnected"))
                loggedOn.completeExceptionally(IOException("Steam disconnected"))
                if (client === c) client = null
            }
            m.subscribe(LoggedOnCallback::class.java) { loggedOn.complete(it.result) }
            m.subscribe(LoggedOffCallback::class.java) { if (client === c) client = null }
            m.subscribe(LicenseListCallback::class.java) {
                if (it.result == EResult.OK) licenses = it.licenseList
                licensed.complete(Unit)
            }
            client = c
            thread(name = "steam-callbacks", isDaemon = true) {
                while (client === c || !wasConnected.isDone) {
                    try {
                        m.runWaitCallbacks(1000L)
                    } catch (e: Exception) {
                        Log.w(TAG, "callbacks", e)
                    }
                }
            }
            c.connect()
            try {
                wasConnected.get(30, TimeUnit.SECONDS)
            } catch (e: Exception) {
                throw IOException("Couldn't reach Steam", e)
            }
            return c
        }
    }

    /** Signed in with the account's refresh token (and its licences here). */
    private fun logOn(c: SteamClient, account: String, refresh: String) {
        loggedOn = CompletableFuture()
        licensed = CompletableFuture()
        c.getHandler(SteamUser::class.java)!!.logOn(
            LogOnDetails(
                username = account,
                accessToken = refresh,
                shouldRememberPassword = true,
                loginID = 0x1c4b5,
            ),
        )
        val result = loggedOn.get(60, TimeUnit.SECONDS)
        if (result != EResult.OK) throw IOException("Steam didn't sign you in ($result)")
        licensed.get(60, TimeUnit.SECONDS)
    }

    /** Signed in already, or with the token kept from before. */
    fun ensureSignedIn(ctx: Context): SteamClient {
        val p = prefs(ctx)
        val account = p.getString("account", null) ?: throw IOException("Sign in to Steam first (More › Lists)")
        val refresh = p.getString("refresh", null) ?: throw IOException("Sign in to Steam first (More › Lists)")
        val c = connect()
        if (c.steamID?.isValid == true && licenses.isNotEmpty()) return c
        logOn(c, account, refresh)
        return c
    }

    /**
     * Sign in with a password; `ask` answers Steam Guard (a code: device's
     * or email's). The account's name, and its games.
     */
    fun signIn(ctx: Context, user: String, password: String, ask: IAuthenticator): Pair<String, List<Int>> {
        val c = connect()
        val details = AuthSessionDetails().apply {
            username = user
            this.password = password
            persistentSession = true
            deviceFriendlyName = "Ichioshi"
            guardData = prefs(ctx).getString("guard", null)
            authenticator = ask
        }
        val session = c.authentication.beginAuthSessionViaCredentials(details).get(60, TimeUnit.SECONDS)
        val result = session.pollingWaitForResult().get(10, TimeUnit.MINUTES)
        prefs(ctx).edit().apply {
            putString("account", result.accountName)
            putString("refresh", result.refreshToken)
            result.newGuardData?.let { putString("guard", it) }
        }.apply()
        logOn(c, result.accountName, result.refreshToken)
        return result.accountName to ownedApps()
    }

    /** Signed out: the token forgotten. */
    fun signOut(ctx: Context) {
        prefs(ctx).edit().remove("account").remove("refresh").apply()
        synchronized(lock) {
            try {
                client?.getHandler(SteamUser::class.java)?.logOff()
                client?.disconnect()
            } catch (e: Exception) {
                Log.w(TAG, "signing out", e)
            }
            client = null
            licenses = emptyList()
        }
    }

    /** The apps your licences give you. */
    fun ownedApps(): List<Int> {
        val c = client ?: return emptyList()
        val apps = c.getHandler(SteamApps::class.java)!!
        val out = linkedSetOf<Int>()
        for (chunk in licenses.chunked(100)) {
            val requests = chunk.map { PICSRequest(it.packageID, it.accessToken) }
            val set = apps.picsGetProductInfo(emptyList(), requests).toFuture().get(60, TimeUnit.SECONDS)
            for (cb in set.results) {
                for (pkg in cb.packages.values) {
                    pkg.keyValues["appids"].children.forEach { out += it.asInteger() }
                }
            }
        }
        return out.toList()
    }

    /** How a game starts on Windows: its program, arguments, folder (relative, with "/"). */
    fun launch(appId: Int): Triple<String, String, String>? {
        val c = client ?: return null
        val apps = c.getHandler(SteamApps::class.java)!!
        val token = apps.picsGetAccessTokens(appId, null).toFuture().get(60, TimeUnit.SECONDS).appTokens[appId] ?: 0L
        val set = apps.picsGetProductInfo(listOf(PICSRequest(appId, token)), emptyList()).toFuture().get(60, TimeUnit.SECONDS)
        val info = set.results.flatMap { it.apps.values }.firstOrNull { it.id == appId } ?: return null
        val launches = info.keyValues["config"]["launch"].children
        fun windows(l: `in`.dragonbra.javasteam.types.KeyValue): Boolean {
            val os = l["config"]["oslist"].asString().orEmpty()
            return os.isEmpty() || os.contains("windows")
        }
        val pick = launches.firstOrNull {
            windows(it) && it["config"]["betakey"].asString().isNullOrEmpty() &&
                it["type"].asString().orEmpty().let { t -> t.isEmpty() || t == "default" || t == "none" }
        } ?: launches.firstOrNull { windows(it) } ?: return null
        val exe = pick["executable"].asString()?.replace('\\', '/')?.trimStart('/') ?: return null
        return Triple(exe, pick["arguments"].asString().orEmpty(), pick["workingdir"].asString().orEmpty().replace('\\', '/'))
    }

    /** A download under way: cancelled with its job. */
    class Download(val job: Job) {
        @Volatile var fraction = 0f
        @Volatile var status = "Asking Steam…"
    }

    /** A game's Windows files from Steam into `dir`, then Goldberg in place of Steam's library. */
    fun download(ctx: Context, appId: Int, dir: File, d: Download) {
        // (Files of its once there, deleted where Android didn't see:
        // forgotten first, else making them again fails, "EEXIST".)
        SharedStorage.forgetGone(ctx, dir)
        try {
            downloadOnce(ctx, appId, dir, d)
        } catch (e: Throwable) {
            if (!SharedStorage.isStale(e) || d.job.isCancelled) throw e
            Log.i(TAG, "a stale file under $dir: forgetting them, and again")
            SharedStorage.forgetGone(ctx, dir)
            downloadOnce(ctx, appId, dir, d)
        }
    }

    private fun downloadOnce(ctx: Context, appId: Int, dir: File, d: Download) {
        val c = ensureSignedIn(ctx)
        dir.mkdirs()
        val done = CompletableFuture<Unit>()
        // (How many pieces at once: by the memory Android gives the app.
        // Each holds up to 8 MB while it's downloaded and again while it's
        // unpacked; 8 and 8 ran out of 256 MB on a phone.)
        val heapMb = (Runtime.getRuntime().maxMemory() / (1024 * 1024)).toInt()
        val downloads = (heapMb / 96).coerceIn(2, 6)
        val decompress = (heapMb / 192).coerceIn(1, 3)
        Log.i(TAG, "downloading with ${heapMb} MB: $downloads downloads, $decompress unpacking at once")
        val downloader = DepotDownloader(c, licenses, false, false, downloads, decompress, 1, true, d.job)
        downloader.addListener(object : IDownloadListener {
            override fun onStatusUpdate(message: String) {
                d.status = message
            }

            override fun onChunkCompleted(depotId: Int, depotPercentComplete: Float, compressedBytes: Long, uncompressedBytes: Long) {
                d.fraction = if (depotPercentComplete > 1f) depotPercentComplete / 100f else depotPercentComplete
                d.status = "Downloading from Steam"
            }

            override fun onDownloadCompleted(item: DownloadItem) {
                done.complete(Unit)
            }

            override fun onDownloadFailed(item: DownloadItem, error: Throwable) {
                done.completeExceptionally(error)
            }
        })
        try {
            downloader.add(AppItem(appId, installDirectory = dir.path, os = "windows"))
            downloader.finishAdding()
            done.get()
        } finally {
            downloader.close()
        }
        d.status = "Setting it up…"
        goldberg(ctx, appId, dir)
        Log.i(TAG, "set up app $appId (Goldberg's Steam library in place)")
    }

    /** Goldberg's steam_api(64).dll in place of the game's, checked before
     * it starts: put in if Steam's is there (Goldberg's is a different
     * size). */
    fun ensureGoldberg(ctx: Context, appId: Int, dir: File) {
        try {
            goldberg(ctx, appId, dir)
        } catch (e: Exception) {
            Log.w(TAG, "Goldberg for app $appId", e)
        }
    }

    /** Goldberg's steam_api(64).dll in place of the game's (theirs kept beside). */
    private fun goldberg(ctx: Context, appId: Int, dir: File) {
        val apis = dir.walkTopDown().filter { it.isFile && (it.name.equals("steam_api.dll", true) || it.name.equals("steam_api64.dll", true)) }.toList()
        Log.i(TAG, "Goldberg: ${apis.size} of Steam's libraries in app $appId")
        if (apis.isEmpty()) return
        // (Goldberg's DLLs come with the app: see scripts/android/build.sh.)
        fun asset(name: String): java.io.InputStream = ctx.assets.open("goldberg/$name")
        val x86 = "steam_api.dll"
        val x64 = "steam_api64.dll"
        for (api in apis) {
            val wanted = if (api.name.equals("steam_api64.dll", true)) x64 else x86
            // (Its size: a compressed asset has no file to measure; its stream
            // says how much is left of it, all of it here.)
            val size = asset(wanted).use { it.available().toLong() }
            if (api.length() == size) {
                Log.i(TAG, "Goldberg: ${api.name} in app $appId is Goldberg's already")
                continue
            }
            val orig = File(api.parentFile, api.name + ".ichioshi-orig")
            if (!orig.exists()) api.renameTo(orig)
            Log.i(TAG, "Goldberg: ${api.name} in app $appId put in place")
            asset(if (api.name.equals("steam_api64.dll", true)) x64 else x86).use { input ->
                api.outputStream().use { input.copyTo(it) }
            }
            File(api.parentFile, "steam_appid.txt").writeText(appId.toString())
            File(api.parentFile, "steam_settings").mkdirs()
            File(api.parentFile, "steam_settings/steam_appid.txt").writeText(appId.toString())
        }
    }
}
