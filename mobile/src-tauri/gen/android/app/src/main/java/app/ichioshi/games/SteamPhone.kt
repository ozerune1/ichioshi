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
 * files downloaded from Steam's servers (through JavaSteam, MIT). Games are
 * played through Steam's own Windows client (SteamWindows). Only the
 * sign-in's refresh token is kept (in the app's own settings), never the
 * password.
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

    /** The account signed in on this phone and its refresh token (Steam's own client takes it too). */
    fun signedIn(c: Context): Pair<String, String>? {
        val p = prefs(c)
        val account = p.getString("account", null) ?: return null
        val refresh = p.getString("refresh", null) ?: return null
        return account to refresh
    }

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
        @Volatile var status = "Contacting Steam…"
        /** Pieces of the game downloaded (whether a try got anywhere). */
        val chunks = java.util.concurrent.atomic.AtomicLong()
    }

    /** A game's Windows files from Steam into `dir`. */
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
                d.chunks.incrementAndGet()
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
        Log.i(TAG, "downloaded app $appId")
    }

    /**
     * Your playtime on Steam (its Player service's owned games): each app's
     * minutes and when last played (Unix time), those played only, as
     * {"games": [{"app", "minutes", "last"}]}.
     */
    fun playtimes(ctx: Context): org.json.JSONObject {
        val c = ensureSignedIn(ctx)
        val unified = c.getHandler(`in`.dragonbra.javasteam.steam.handlers.steamunifiedmessages.SteamUnifiedMessages::class.java)
            ?: throw IOException("Steam's services aren't available")
        val player = unified.createService(`in`.dragonbra.javasteam.rpc.service.Player::class.java)
        val request = `in`.dragonbra.javasteam.protobufs.steamclient.SteammessagesPlayerSteamclient.CPlayer_GetOwnedGames_Request.newBuilder()
            .setSteamid(c.steamID!!.convertToUInt64())
            .setIncludePlayedFreeGames(true)
            .setIncludeAppinfo(false)
            .build()
        val response = player.getOwnedGames(request).toFuture().get(60, TimeUnit.SECONDS)
        if (response.result != EResult.OK) throw IOException("Steam didn't report your playtime (${response.result})")
        val games = org.json.JSONArray()
        for (g in response.body.gamesList) {
            if (g.playtimeForever == 0 && g.rtimeLastPlayed == 0) continue
            games.put(
                org.json.JSONObject()
                    .put("app", g.appid)
                    .put("minutes", g.playtimeForever)
                    .put("last", g.rtimeLastPlayed.toLong() and 0xffffffffL),
            )
        }
        Log.i(TAG, "playtime: ${games.length()} games played")
        return org.json.JSONObject().put("games", games)
    }

    /**
     * What Steam's client needs to see a game as installed (its manifest,
     * appmanifest_<id>.acf): its name, its folder's, its build, and each
     * depot's manifest (the public branch's) and size; whose account.
     */
    class AppInfo(
        val name: String,
        val installDir: String,
        val buildId: String,
        val manifests: Map<Int, Pair<Long, Long>>,
        val owner: Long,
    )

    fun appInfo(ctx: Context, appId: Int): AppInfo? {
        val c = ensureSignedIn(ctx)
        val apps = c.getHandler(SteamApps::class.java)!!
        val token = apps.picsGetAccessTokens(appId, null).toFuture().get(60, TimeUnit.SECONDS).appTokens[appId] ?: 0L
        val set = apps.picsGetProductInfo(listOf(PICSRequest(appId, token)), emptyList()).toFuture().get(60, TimeUnit.SECONDS)
        val info = set.results.flatMap { it.apps.values }.firstOrNull { it.id == appId } ?: return null
        val kv = info.keyValues
        val installDir = kv["config"]["installdir"].asString()?.takeIf { it.isNotBlank() } ?: return null
        val depots = kv["depots"]
        val manifests = mutableMapOf<Int, Pair<Long, Long>>()
        for (d in depots.children) {
            val id = d.name?.toIntOrNull() ?: continue
            val public = d["manifests"]["public"]
            // (An object: {gid, size, download}; or, older, the gid alone.)
            val gid = (public["gid"].asString() ?: public.asString())?.toLongOrNull() ?: continue
            val size = public["size"].asString()?.toLongOrNull() ?: 0L
            manifests[id] = gid to size
        }
        return AppInfo(
            name = kv["common"]["name"].asString().orEmpty(),
            installDir = installDir,
            buildId = depots["branches"]["public"]["buildid"].asString().orEmpty(),
            manifests = manifests,
            owner = c.steamID?.convertToUInt64() ?: 0L,
        )
    }
}
