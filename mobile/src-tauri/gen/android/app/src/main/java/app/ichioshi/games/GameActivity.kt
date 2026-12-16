package app.ichioshi.games

import android.annotation.SuppressLint
import android.app.Activity
import android.graphics.Color
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import app.ichioshi.games.compat.PluviaApp
import com.winlator.alsaserver.ALSAClient
import com.winlator.container.Container
import com.winlator.container.ContainerManager
import com.winlator.contents.ContentsManager
import com.winlator.core.envvars.EnvVars
import com.winlator.core.WineInfo
import com.winlator.widget.XServerViewGL
import com.winlator.xconnector.UnixSocketConfig
import com.winlator.xenvironment.ImageFs
import com.winlator.xenvironment.XEnvironment
import com.winlator.xenvironment.components.ALSAServerComponent
import com.winlator.xenvironment.components.BionicProgramLauncherComponent
import com.winlator.xenvironment.components.SysVSharedMemoryComponent
import com.winlator.xenvironment.components.XServerComponent
import com.winlator.xserver.Pointer
import com.winlator.xserver.ScreenInfo
import com.winlator.xserver.XServer
import org.json.JSONObject
import java.io.File
import kotlin.concurrent.thread

/**
 * A Windows game (a visual novel from GOG), run by Ichioshi's own runtime:
 * its parts got ready (downloaded the first time), a Wine prefix of its own,
 * then an X server shown here, with Wine (Proton, for ARM; FEX emulating
 * x86) running the game on it. Built from GameNative's and Winlator's
 * runtime (GPL-3.0). Touch moves the mouse; a tap clicks; two fingers
 * right-click; a pinch zooms in (a slide then moves the view, only a tap
 * clicks).
 */
class GameActivity : Activity() {
    companion object {
        private const val TAG = "IchioshiGame"
        /** A tap's press, this long after the pointer got there. */
        private const val HOVER_MS = 100L
        /** A click's button, down at least this long. */
        private const val HOLD_MS = 80L
        /** Between one click's release and the next press. */
        private const val GAP_MS = 20L
        const val EXTRA_TITLE = "title"
        const val EXTRA_DIR = "dir"
        const val EXTRA_EXE = "exe"
        const val EXTRA_ARGS = "args"
        const val EXTRA_WORKING_DIR = "workingDir"
        const val EXTRA_ID = "id"
        const val EXTRA_LOCALE = "locale"
        /** What runs it, as picked (empty: automatic): GameNative's Proton
         * build ("proton-9.0"), the graphics driver ("system": the phone's
         * own), DXVK's version, the desktop's size ("native", "1080",
         * "720"), and whether a game in a window is sent Alt+Enter. */
        const val EXTRA_PROTON = "proton"
        const val EXTRA_DRIVER = "driver"
        const val EXTRA_DXVK = "dxvk"
        const val EXTRA_RESOLUTION = "resolution"
        const val EXTRA_FULLSCREEN = "fullscreen"
        /** Its Steam app (0: not Steam's): started through Steam's own
         * Windows client, in the prefix Steam games share (SteamWindows). */
        const val EXTRA_STEAM_APP = "steamApp"
        /** A Steam game's saves synced with Steam Cloud, not played: see syncOnly. */
        const val EXTRA_SYNC_ONLY = "syncOnly"
        /** It's a game's installer (its release's), not the game: its
         * time isn't played, and it's left when it closes, however soon. */
        const val EXTRA_INSTALLING = "installing"
        /** In its result: how long the game ran (seconds). */
        const val RESULT_PLAYED = "played"
        /** In its result: where its Windows' drive C: is (what an installer
         * installed is looked for there). */
        const val RESULT_DRIVE_C = "driveC"
        /** In its saved state: it's the game started again with Box64 (retryWithBox64). */
        private const val STATE_RETRIED = "retriedWithBox64"
    }

    private lateinit var status: TextView
    private lateinit var bar: ProgressBar
    private lateinit var frame: FrameLayout
    private lateinit var box: LinearLayout
    private var environment: XEnvironment? = null
    private var display: XServerViewGL? = null
    /** Wine's output: the last lines (shown if it stops), all of it in a log. */
    private val lastLines = ArrayDeque<String>()
    private var log: java.io.PrintWriter? = null
    /** When Wine last said something. */
    @Volatile private var lastOutput = 0L
    private val listen = com.winlator.core.Callback<String> { line ->
        lastOutput = System.currentTimeMillis()
        // (Its 32-bit code at an instruction FEX won't run: Box64's next, see retryWithBox64.)
        // (Not Steam's: its prefix is every Steam game's, and Steam's client 32-bit.)
        if (!fexRejected && steamApp <= 0 && Emulator32.rejected(line) && Emulator32.isFex(gameContainer?.emulator)) {
            fexRejected = true
            Log.w(TAG, "FEX wouldn't run the game's 32-bit code: $line")
        }
        // (Steam's client saying it's stuck: see waitForCloud.)
        if (steamApp > 0 && "appears to have stalled" in line) steamStalledAt = lastOutput
        synchronized(lastLines) {
            if (line.isNotBlank()) {
                lastLines.addLast(line.take(300))
                while (lastLines.size > 12) lastLines.removeFirst()
            }
            log?.println(line)
            log?.flush()
        }
    }
    @Volatile private var closing = false
    private var logFile: File? = null
    /** The game's prefix (its "emulator" what runs its 32-bit code). */
    @Volatile private var gameContainer: Container? = null
    /** Its 32-bit code stopped at an instruction FEX wouldn't run (see Emulator32). */
    @Volatile private var fexRejected = false
    private val retrying = java.util.concurrent.atomic.AtomicBoolean(false)
    /** This is the game started again with Box64 (its logs then go on, not over the first's). */
    private var retried = false
    /** Its Steam app (0: not a Steam game). */
    private val steamApp by lazy { intent.getIntExtra(EXTRA_STEAM_APP, 0) }
    /**
     * Its saves synced with Steam Cloud, not played: Steam downloads them
     * only as it launches the game, so it's launched, and closed at once
     * when its process shows (before it touches its saves); Steam uploads
     * after, as after playing (afterSteamGame). Its time isn't counted.
     */
    private val syncOnly by lazy { steamApp > 0 && intent.getBooleanExtra(EXTRA_SYNC_ONLY, false) }
    /** A game's installer run (see EXTRA_INSTALLING). */
    private val installing by lazy { steamApp <= 0 && intent.getBooleanExtra(EXTRA_INSTALLING, false) }
    /** Its prefix's drive C: (said back as it closes). */
    @Volatile private var driveC = ""
    /** The game's process seen running (a Steam game's: Steam started it). */
    @Volatile private var gameSeen = false
    /** When the game was first seen running, and last (its time played). */
    @Volatile private var firstSeenAt = 0L
    @Volatile private var lastSeenAt = 0L
    /** Steam asked to shut down (after the game), when. */
    @Volatile private var shutdownAsked = 0L
    /** Waiting for Steam to upload the game's saves (after it ended), since when. */
    @Volatile private var savingSince = 0L
    /** The game asked to close (Back), when. */
    @Volatile private var gameCloseAsked = 0L
    /** Steam's client said it had stalled, when. */
    @Volatile private var steamStalledAt = 0L
    /** Steam's cloud log's length when the game started: what Steam did after, read from there. */
    @Volatile private var cloudMark = -1L
    /** Steam's Wine prefix (a Steam game's), its logs' folder, and its cloud log. */
    private val steamContainer by lazy {
        if (steamApp <= 0) null else ContainerManager(this).getContainerById("ichioshi-" + SteamWindows.CONTAINER)
    }
    private val steamLogs by lazy { steamContainer?.let { File(SteamWindows.steamDir(it), "logs") } }
    private val cloudLog by lazy { steamLogs?.let { File(it, "cloud_log.txt") } }
    /** The cover over the display (its line, and its button to stop waiting), while one shows. */
    private var cover: LinearLayout? = null
    private var coverLine: TextView? = null
    private var coverSkip: TextView? = null
    /** Android's keyboard's typing, sent to Wine. */
    private var keyInput: KeyInput? = null

    @SuppressLint("SetTextI18n")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        retried = savedInstanceState?.getBoolean(STATE_RETRIED) == true
        // (Back on newer Android: through its dispatcher.)
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT) { back() }
        }
        GameService.say(this, intent.getStringExtra(EXTRA_TITLE) ?: "a game", if (syncOnly) "Syncing saves with Steam Cloud…" else null)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = (View.SYSTEM_UI_FLAG_FULLSCREEN
            or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY)
        frame = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(48, 48, 48, 48)
        }
        val title = TextView(this).apply {
            text = intent.getStringExtra(EXTRA_TITLE) ?: "Game"
            setTextColor(Color.WHITE)
            textSize = 22f
            gravity = Gravity.CENTER
        }
        status = TextView(this).apply {
            text = "Getting ready…"
            setTextColor(Color.LTGRAY)
            textSize = 15f
            gravity = Gravity.CENTER
            setPadding(0, 24, 0, 24)
        }
        bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply { max = 1000 }
        box.addView(title)
        box.addView(status)
        box.addView(bar, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT))
        frame.addView(box, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        setContentView(frame)
        record()
        if (retried) {
            status.text = "Starting it again with Box64…"
            toast("The phone's x86 emulator, FEX, couldn't run this game's code (an instruction it doesn't run in 32-bit games yet, such as AVX's): starting it again with Box64, the other one. It's kept for this game.")
        }
        // (GameNative's app sets up its controller manager as it starts;
        // the window handler asks it.)
        try {
            com.winlator.inputcontrols.ControllerManager.getInstance().init(this)
        } catch (e: Throwable) {
            Log.w(TAG, "controllers", e)
        }
        thread(name = "ichioshi-game") { prepareAndRun() }
    }

    /** This process's own system log (its crashes too, as Android reports
     * them), beside the game: ichioshi-logcat.log. A Java crash is also
     * written there before the process goes. */
    private var logcat: java.lang.Process? = null
    private var logcatFile: File? = null

    private fun record() {
        val folder = intent.getStringExtra(EXTRA_DIR)?.let { File(it).parentFile } ?: return
        try {
            folder.mkdirs()
            val f = File(folder, "ichioshi-logcat.log")
            logcat = ProcessBuilder("logcat", "-v", "threadtime", "-T", "1")
                .redirectErrorStream(true)
                // (Started again with Box64: after the first try's, which says why.)
                .redirectOutput(if (retried) ProcessBuilder.Redirect.appendTo(f) else ProcessBuilder.Redirect.to(f))
                .start()
            logcatFile = f
        } catch (e: Exception) {
            Log.w(TAG, "no logcat", e)
        }
        val before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { t, e ->
            Log.e(TAG, "crashed in ${t.name}", e)
            try {
                synchronized(lastLines) { log?.println("Ichioshi crashed in ${t.name}: ${Log.getStackTraceString(e)}"); log?.flush() }
            } catch (_: Exception) {}
            before?.uncaughtException(t, e)
        }
    }

    private fun say(what: String, progress: Float?) {
        runOnUiThread {
            status.text = what
            if (progress == null) {
                bar.isIndeterminate = true
            } else {
                bar.isIndeterminate = false
                bar.progress = (progress * 1000).toInt()
            }
        }
    }

    private fun fail(what: String, e: Throwable?) {
        Log.e(TAG, what, e)
        val tail = synchronized(lastLines) { lastLines.joinToString("\n") }
        runOnUiThread {
            // (Over the display, if it's up.)
            if (box.parent == null) {
                frame.removeAllViews()
                frame.addView(box, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
            }
            status.text = what + (e?.message?.let { "\n\n$it" } ?: "") +
                (if (tail.isNotEmpty()) "\n\nWine said:\n$tail" else "") +
                (logFile?.let { "\n\nAll of it: ${it.path}" } ?: "") +
                (logcatFile?.let { "\nThe phone's log: ${it.path}" } ?: "") +
                "\n\nIchioshi's runtime for Windows games is new and doesn't run every game (or phone) yet."
            status.textSize = if (tail.isNotEmpty()) 12f else 15f
            status.gravity = if (tail.isNotEmpty()) Gravity.START else Gravity.CENTER
            bar.visibility = View.GONE
        }
    }

    private fun prepareAndRun() {
        // The runtime's libraries are ARM's (64-bit): this app has to be
        // running as one.
        if (!System.getProperty("os.arch").orEmpty().contains("aarch64")) {
            return fail("Windows games need a 64-bit ARM phone (most phones are).", null)
        }
        try {
            val picked = RuntimeParts.Picked(
                proton = intent.getStringExtra(EXTRA_PROTON).orEmpty(),
                driver = intent.getStringExtra(EXTRA_DRIVER).orEmpty(),
                dxvk = intent.getStringExtra(EXTRA_DXVK).orEmpty(),
            )
            val ready = RuntimeParts.ensure(this, picked) { what, p -> say(what, p) }
            Log.i(TAG, "runs with ${ready.wine}, ${ready.graphics}, desktop ${screenSize()}, full screen ${fullScreenWanted()}")
            if (closing) return
            say("Setting up its Windows…", null)
            val container = container(ready) ?: return fail("Couldn't set up its Windows (Wine prefix).", null)
            gameContainer = container
            Log.i(TAG, "its 32-bit code: ${if (Emulator32.isFex(container.emulator)) "FEX" else "Box64 (WOWBox64)"}")
            driveC = File(container.rootDir, ".wine/drive_c").path
            if (closing) return
            // A Steam game: Steam's client in the prefix (got the first
            // time), the game in its library.
            val dir = intent.getStringExtra(EXTRA_DIR)
            if (steamApp > 0 && dir != null) {
                try {
                    SteamWindows.prepare(this, container, steamApp, File(dir)) { what, p -> say(what, p) }
                } catch (e: Exception) {
                    return fail(e.message ?: "Couldn't get Steam ready.", e)
                }
                if (!SteamWindows.installed(container)) say("Installing Steam (the first time: it then updates itself, which takes a while)…", null)
            }
            // Its Wine (Proton), its prefix as the user's home, and what this
            // launch needs (graphics, Direct3D, sound): before the display.
            val imageFs = ImageFs.find(this)
            val contents = ContentsManager(this)
            contents.syncContents()
            val wineInfo = WineInfo.fromIdentifier(this, contents, container.wineVersion)
            if (wineInfo.path != null) imageFs.setWinePath(wineInfo.path)
            Log.i(TAG, "Wine: ${container.wineVersion} at ${wineInfo.path}")
            activate(container)
            val vars = EnvVars()
            GameSetup.prepare(this, container, imageFs, vars, ready.graphics, ready.driver, intent.getStringExtra(EXTRA_DIR)) { what, p -> say(what, p) }
            if (closing) return
            runOnUiThread { start(container, Launching(imageFs, contents, wineInfo, vars)) }
        } catch (e: Throwable) {
            fail("Couldn't get the runtime ready.", e)
        }
    }

    /** The game's own Wine prefix (made the first time), its folder as drive D:. */
    private fun container(ready: RuntimeParts.Ready): Container? {
        val wine = ready.wine
        // (Steam games share one, Steam's client and its sign-in in it.)
        val id = "ichioshi-" + if (steamApp > 0) SteamWindows.CONTAINER else (intent.getStringExtra(EXTRA_ID) ?: "game")
        val manager = ContainerManager(this)
        val dir = intent.getStringExtra(EXTRA_DIR) ?: return null
        val existing = manager.getContainerById(id)
        val made = existing ?: run {
            // (One left half-made by an earlier try: made again.)
            val half = File(ImageFs.find(this).rootDir, "home/${ImageFs.USER}-$id")
            if (half.exists()) half.deleteRecursively()
            val data = JSONObject()
                .put("name", if (steamApp > 0) "Steam" else intent.getStringExtra(EXTRA_TITLE) ?: "Game")
                .put("wineVersion", wine)
                .put("drives", "D:$dir")
                .put("screenSize", screenSize())
                .put("containerVariant", Container.BIONIC)
                .put("emulator", "FEXCore")
                .put("audioDriver", "alsa")
            manager.createContainer(id, data)
        } ?: return null
        made.drives = "D:$dir"
        // (Another Proton picked for it since: its prefix is that one's now.)
        if (made.wineVersion != wine) made.wineVersion = wine
        ready.fex?.let { made.setFEXCoreVersion(it) }
        ready.wowbox?.let { made.setBox64Version(it) }
        made.saveData()
        return made
    }


    private fun screenSize(): String {
        val m = resources.displayMetrics
        val (w, h) = maxOf(m.widthPixels, m.heightPixels) to minOf(m.widthPixels, m.heightPixels)
        val scale = when (intent.getStringExtra(EXTRA_RESOLUTION)) {
            // 1080 or 720 high, the phone's shape (at least 1280 wide).
            "1080" -> maxOf(1080f / h, 1280f / w)
            "720" -> maxOf(720f / h, 1280f / w)
            // The phone's own resolution (a game then opens its window at
            // 1080p, or full screen at the phone's; see askFullScreen), and
            // at least 1080 high and 1280 wide: some games won't start unless
            // their window, title bar and all, fits.
            else -> maxOf(1280f / w, 1080f / h, 1f)
        }
        return "${(w * scale).toInt() / 2 * 2}x${(h * scale).toInt() / 2 * 2}"
    }

    /** Whether a game opening in a window is sent Alt+Enter (as picked;
     * on unless turned off). */
    private fun fullScreenWanted() = intent.getBooleanExtra(EXTRA_FULLSCREEN, true)

    /**
     * Its prefix made the user's home ("home/xuser", a link to it). A real
     * folder in the link's place (which can't be deleted for one) is moved
     * aside: Wine would otherwise run in it, not the game's own.
     */
    private fun activate(container: Container) {
        val manager = ContainerManager(this)
        manager.activateContainer(container)
        val home = File(container.rootDir.parentFile, ImageFs.USER)
        if (home.canonicalPath != container.rootDir.canonicalPath) {
            if (home.isDirectory && !java.nio.file.Files.isSymbolicLink(home.toPath())) {
                val aside = File(home.parentFile, ImageFs.USER + "-unlinked-" + System.currentTimeMillis())
                Log.w(TAG, "home/${ImageFs.USER} was a folder: moved to ${aside.name}")
                home.renameTo(aside)
            }
            manager.activateContainer(container)
            if (home.canonicalPath != container.rootDir.canonicalPath) {
                throw java.io.IOException("its Windows (Wine prefix) couldn't be made the user's home")
            }
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    /** What's been made ready for the game's launch. */
    private class Launching(val imageFs: ImageFs, val contents: ContentsManager, val wineInfo: WineInfo, val vars: EnvVars)

    private fun start(container: Container, l: Launching) {
        val screen = screenSize()
        PluviaApp.screenSize = screen
        val xServer: XServer
        val view: XServerViewGL
        try {
            xServer = XServer(ScreenInfo(screen), false)
            // GameNative's GL display (its other view draws through Vulkan
            // or SurfaceFlinger), its renderer the X server's.
            view = XServerViewGL(this, xServer)
            xServer.renderer = view.renderer
            // No pointer drawn: it's a touch screen.
            view.renderer.setCursorVisible(false)
            // Only the game: Wine's desktop (explorer's) isn't drawn, nor
            // Proton's touch-keyboard helper's window (tabtip's, 119x34 at the
            // desktop's corner when shown), and the game's window fills the
            // screen (drawn stretched, its title bar not; touch is mapped
            // back), as GameNative shows games.
            view.renderer.setUnviewableWMClasses(
                *if (steamApp > 0) arrayOf("explorer.exe", "tabtip.exe", "conhost.exe") else arrayOf("explorer.exe", "tabtip.exe"),
            )
            view.renderer.forceFullscreenWMClass = exeName()
            // Its window handler (window focus, processes; Wine's side talks
            // to it), as GameNative's screen makes it.
            xServer.winHandler = com.winlator.winhandler.WinHandler(xServer, view)
            display = view
        } catch (e: Throwable) {
            return fail("Couldn't start the runtime's display.", e)
        }
        frame.removeAllViews()
        frame.addView(view, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        view.setOnTouchListener { v, e -> touch(xServer, v, e) }
        coverUntilShown(xServer)
        addKeyboard(xServer)

        thread(name = "ichioshi-wine") {
            try {
                // Wine left running from an earlier launch (its server among
                // them) would keep this one waiting: gone first, as
                // GameNative does.
                try {
                    com.winlator.core.ProcessHelper.hardKillStaleWineProcesses()
                } catch (e: Exception) {
                    Log.w(TAG, "Wine from an earlier launch", e)
                }
                val imageFs = l.imageFs
                val rootPath = imageFs.rootDir.path
                val contents = l.contents
                val wineProfile = contents.getProfileByEntryName(container.wineVersion)
                val wineInfo = l.wineInfo
                val env = XEnvironment(this, imageFs)
                env.addComponent(SysVSharedMemoryComponent(xServer, UnixSocketConfig.createSocket(rootPath, UnixSocketConfig.SYSVSHM_SERVER_PATH)))
                env.addComponent(XServerComponent(xServer, UnixSocketConfig.createSocket(rootPath, UnixSocketConfig.XSERVER_PATH)))
                val vars = l.vars
                vars.put("WINEPREFIX", imageFs.wineprefix)
                vars.put("MESA_DEBUG", "silent")
                vars.put("MESA_NO_ERROR", "1")
                vars.put("WINEESYNC", "1")
                // Wine's own synchronization through its server, not Proton
                // 11's "userspace ntsync" (locks in a file shared by the
                // server and every Wine process): with it, the server's
                // main thread waited on one of those locks forever at the
                // first request, the game's screen black. (GameNative's
                // known-good settings for a visual novel use Proton 9,
                // which hasn't it.)
                vars.put("PROTON_NO_NTSYNC", "1")
                // Its locale: one name (LC_ALL), or each part's, as setlocale
                // writes them ("LC_CTYPE=ja_JP.UTF-8;LC_MESSAGES=en_US.UTF-8"):
                // Wine takes Windows' code page from LC_CTYPE (a Japanese
                // game's text in Japan's) and its language from LC_MESSAGES
                // (the one a game starts in: its files', English).
                intent.getStringExtra(EXTRA_LOCALE)?.takeIf { it.isNotEmpty() }?.let { l ->
                    if ('=' !in l) {
                        vars.put("LC_ALL", l)
                        container.setLC_ALL(l)
                    } else for (part in l.split(';')) {
                        val kv = part.split('=', limit = 2)
                        if (kv.size == 2 && kv[0].startsWith("LC_") && kv[0] != "LC_ALL" && kv[1].isNotEmpty()) {
                            vars.put(kv[0], kv[1])
                        }
                    }
                }
                Log.i(TAG, "locale: " + listOf("LC_ALL", "LC_CTYPE", "LC_MESSAGES").filter { vars.has(it) }.joinToString(", ") { "$it=${vars.get(it)}" })
                // (Each part the game loads, and its crashes: how far it got.
                // Not with Steam's client, whose browser loads a great many.)
                // (Steam's: each program it starts, and how it went.)
                vars.put("WINEDEBUG", if (steamApp > 0) "fixme-all,warn+seh,+process,err+module,warn+dwrite" else "fixme-all,warn+seh,+loaddll")
                vars.put("ANDROID_ALSA_SERVER", rootPath + UnixSocketConfig.ALSA_SERVER_PATH)
                vars.put("ANDROID_ASERVER_USE_SHM", "true")
                env.addComponent(ALSAServerComponent(UnixSocketConfig.createSocket(rootPath, UnixSocketConfig.ALSA_SERVER_PATH), ALSAClient.Options.fromKeyValueSet(null)))
                val launcher = BionicProgramLauncherComponent(contents, wineProfile)
                launcher.setContainer(container)
                launcher.setWineInfo(wineInfo)
                val exe = intent.getStringExtra(EXTRA_EXE) ?: ""
                val args = intent.getStringExtra(EXTRA_ARGS) ?: ""
                val windowsExe = if (steamApp > 0) "C:\\windows\\system32\\cmd.exe" else "D:\\" + exe.replace('/', '\\')
                // Through GameNative's winhandler.exe (in its prefix), as it starts
                // its games: it keeps the desktop up while the game runs and
                // talks to the window handler. The desktop isn't named "shell"
                // (Winlator's), the one name Wine gives a taskbar: a taskbar is
                // above every window, a full-screen game's too, and Wine
                // didn't draw the game's bottom 20 rows under it (they
                // flickered, the taskbar itself not drawn here).
                // (A Steam game: Steam's client started, which starts it.)
                val runArgs = if (steamApp > 0) "/c ${SteamWindows.RUN_BAT} $steamApp" else args
                // A game: its folder (/dir) and its program's bare name, as
                // Winlator and GameNative start theirs. Given its whole path,
                // a program could see that path with its backslashes doubled
                // ("D:\\lib\\…"): one that finds its files from it (Ren'Py's
                // launcher) went a folder short and couldn't start. The
                // folder's spaces escaped ("\ ") for the command's splitting;
                // the drive's root said as "D:\." (a trailing "\ " would read
                // as an escaped space).
                val start = if (steamApp > 0) "\"$windowsExe\"" else {
                    val inDrive = exe.replace('/', '\\').trim('\\')
                    val folder = ("D:\\" + inDrive.substringBeforeLast('\\', "")).trimEnd('\\')
                        .let { if (it == "D:") "D:\\." else it }
                    "/dir ${folder.replace(" ", "\\ ")} \"${inDrive.substringAfterLast('\\')}\""
                }
                val command = "wine explorer /desktop=ichioshi,$screen winhandler.exe $start" + if (runArgs.isNotEmpty()) " $runArgs" else ""
                Log.i(TAG, "starting: $command")
                launcher.setGuestExecutable(command)
                vars.put("WINEPATH", "D:\\")
                launcher.setBindingPaths(arrayOf(intent.getStringExtra(EXTRA_DIR) ?: ""))
                // Started in its own folder (visual novels read their data from there).
                intent.getStringExtra(EXTRA_DIR)?.let { dir ->
                    val wd = intent.getStringExtra(EXTRA_WORKING_DIR).orEmpty()
                    val exeDir = File(dir, exe).parentFile
                    launcher.setWorkingDir(if (wd.isNotEmpty()) File(dir, wd) else exeDir ?: File(dir))
                }
                if (steamApp > 0) launcher.setWorkingDir(SteamWindows.driveC(container))
                vars.putAll(container.envVars)
                // Steam's own client: Proton's loader otherwise loads its
                // stand-in (lsteamclient, which talks to a Linux Steam that
                // isn't here) in place of Steam's steamclient64.dll, and
                // Steam stopped: "unable to load native steamclient library".
                if (steamApp > 0) vars.put("PROTON_DISABLE_LSTEAMCLIENT", "1")
                for ((k, v) in Emulator32.vars(container.emulator)) vars.put(k, v)
                launcher.setEnvVars(vars)
                val started = System.currentTimeMillis()
                launcher.setTerminationCallback { code ->
                    Log.i(TAG, "the game ended ($code)")
                    val ran = System.currentTimeMillis() - started
                    when {
                        closing -> {}
                        fexRejected && steamApp <= 0 -> retryWithBox64()
                        // An installer: done (or given up), however soon;
                        // what it installed is looked for. Stopped by
                        // Wine: said, with what Wine said.
                        installing && code == 0 -> runOnUiThread { finish() }
                        installing -> fail("Its installer stopped (code $code) after ${ran / 1000} seconds.", null)
                        // Steam's client closed: after the game or when asked
                        // (back to Ichioshi), or before it started (said).
                        // (Steam restarts itself after updating: still running,
                        // so waited for.)
                        steamApp > 0 -> whenSteamGone {
                            val secs = (System.currentTimeMillis() - started) / 1000
                            if (gameSeen || shutdownAsked != 0L) runOnUiThread { finish() } else fail("Steam closed after $secs seconds, before the game started.", null)
                        }
                        // Played, and closed: back to Ichioshi.
                        code == 0 && ran > 60_000 -> runOnUiThread { finish() }
                        // Otherwise said, with what Wine said (not just closed).
                        code == 0 -> fail("The game closed after ${ran / 1000} seconds.", null)
                        else -> fail("Wine stopped (code $code) after ${ran / 1000} seconds.", null)
                    }
                }
                env.addComponent(launcher)
                environment = env
                // Wine's output: beside the game (ichioshi-wine.log).
                try {
                    val f = File(File(intent.getStringExtra(EXTRA_DIR) ?: filesDir.path).parentFile ?: filesDir, "ichioshi-wine.log")
                    // (Started again with Box64: after the first try's, which says why.)
                    log = java.io.PrintWriter(java.io.FileWriter(f, retried))
                    if (retried) log?.println("ichioshi: started again, its 32-bit code with Box64 (WOWBox64), FEX having stopped at an instruction of it")
                    logFile = f
                } catch (e: Exception) {
                    Log.w(TAG, "no log", e)
                }
                com.winlator.core.ProcessHelper.addDebugCallback(listen)
                xServer.winHandler.start()
                lastOutput = System.currentTimeMillis()
                env.startEnvironmentComponents()
                watch()
                watchGameExit()
            } catch (e: Throwable) {
                fail("Couldn't start the game.", e)
            }
        }
    }

    /**
     * Wine quiet for 20 seconds in its first two minutes (it says something
     * every few milliseconds while starting): each of its processes, its
     * state and what it's waiting on, in the log, once.
     */
    private fun watch() {
        val started = System.currentTimeMillis()
        thread(name = "ichioshi-watch", isDaemon = true) {
            while (!closing && System.currentTimeMillis() - started < 120_000) {
                Thread.sleep(5_000)
                if (System.currentTimeMillis() - lastOutput < 20_000) continue
                // (A Steam game: Steam's own logs copied out now too.)
                copySteamLogs()
                val lines = mutableListOf("ichioshi: Wine said nothing for 20 seconds; its processes:")
                for (pid in com.winlator.core.ProcessHelper.listRunningWineProcesses().distinct()) {
                    fun read(dir: File, name: String) = try {
                        File(dir, name).readText().replace('\u0000', ' ').trim()
                    } catch (e: Exception) {
                        "?"
                    }
                    val proc = File("/proc/$pid")
                    val state = read(proc, "stat").substringAfterLast(") ").substringBefore(' ')
                    lines += "  $pid [$state] ${read(proc, "cmdline").take(160)}"
                    // (What a lock wait's lock is in: its address's mapping.)
                    val maps = read(proc, "maps").lines()
                    fun mapping(address: String): String {
                        val a = address.removePrefix("0x").toULongOrNull(16) ?: return "?"
                        val line = maps.firstOrNull { m ->
                            val range = m.substringBefore(' ').split('-')
                            val lo = range.getOrNull(0)?.toULongOrNull(16)
                            val hi = range.getOrNull(1)?.toULongOrNull(16)
                            lo != null && hi != null && a >= lo && a < hi
                        } ?: return "unmapped"
                        return line.split(Regex("\\s+"), limit = 6).getOrNull(5)?.ifBlank { "anonymous" } ?: "anonymous"
                    }
                    proc.resolve("task").listFiles()?.sortedBy { it.name.toIntOrNull() ?: 0 }?.take(16)?.forEach { t ->
                        val tstate = read(t, "stat").substringAfterLast(") ").substringBefore(' ')
                        val call = read(t, "syscall").split(' ')
                        val lock = if (call.firstOrNull() == "98" && call.size > 1) " lock=${call[1]} in ${mapping(call[1])}" else ""
                        lines += "    ${t.name} ${read(t, "comm")} [$tstate] wchan=${read(t, "wchan")} syscall=${call.firstOrNull()}$lock"
                    }
                }
                for (line in lines) {
                    Log.w(TAG, line)
                    listen.call(line)
                }
                break
            }
        }
    }

    /** The game's program's name ("Game.exe"). */
    private fun exeName(): String =
        (intent.getStringExtra(EXTRA_EXE) ?: "").substringAfterLast('/').substringAfterLast('\\')

    /**
     * Black, "Starting…", over the display until the game's first window
     * shows (Wine's own start, its desktop hidden, is a black screen).
     */
    private fun coverUntilShown(xServer: XServer) {
        val cover = TextView(this).apply {
            text = if (syncOnly) {
                "Syncing ${intent.getStringExtra(EXTRA_TITLE) ?: "the game"}'s saves with Steam Cloud…"
            } else if (installing) {
                "Starting ${intent.getStringExtra(EXTRA_TITLE) ?: "the game"}'s installer…"
            } else {
                "Starting ${intent.getStringExtra(EXTRA_TITLE) ?: "the game"}…"
            }
            setTextColor(android.graphics.Color.LTGRAY)
            setBackgroundColor(android.graphics.Color.BLACK)
            gravity = android.view.Gravity.CENTER
            textSize = 16f
        }
        frame.addView(cover, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        val name = exeName()
        lateinit var listener: com.winlator.xserver.WindowManager.OnWindowModificationListener
        fun uncover(listening: Boolean = false) = runOnUiThread {
            if (cover.parent != null) {
                frame.removeView(cover)
                // (What the game's windows are, in the log, once it's shown.)
                frame.postDelayed({ logWindows(xServer) }, 3_000)
                frame.postDelayed({ logWindows(xServer) }, 30_000)
            }
            if (!listening) xServer.windowManager.removeOnWindowModificationListener(listener)
        }
        listener = object : com.winlator.xserver.WindowManager.OnWindowModificationListener {
            fun check(window: com.winlator.xserver.Window) {
                // (A Steam game: Steam's own windows shown too, its sign-in
                // and its first update among them.)
                if (steamApp > 0 && window.className.contains("steam", ignoreCase = true)) uncover(listening = true)
                // (Syncing: the game's closed as it starts, never shown.)
                if (!syncOnly && name.isNotEmpty() && window.className.contains(name, ignoreCase = true)) {
                    if (fullScreenWatched.compareAndSet(false, true)) {
                        runOnUiThread { frame.postDelayed({ askFullScreen(xServer) }, 1_500) }
                    }
                    uncover()
                }
            }
            override fun onMapWindow(window: com.winlator.xserver.Window) = check(window)
            override fun onUpdateWindowContent(window: com.winlator.xserver.Window) = check(window)
        }
        xServer.windowManager.addOnWindowModificationListener(listener)
        // (A game that never makes a window of its own: shown anyway.)
        frame.postDelayed({ uncover(listening = steamApp > 0) }, 90_000)
    }

    /** Alt+Enter sent (or not needed): once a launch. */
    @Volatile private var fullScreenAsked = false
    private val fullScreenWatched = java.util.concurrent.atomic.AtomicBoolean(false)

    /**
     * The game's main window (its program's outermost one, the largest), once
     * it shows (looked for each second, for half a minute): when it's a window
     * smaller than Wine's desktop, Alt+Enter, which most engines take for full
     * screen: the game then draws at the desktop's size, the phone's. A game
     * that remembers it starts full screen next time, covering the desktop
     * (as big as the game asked for, if it changed the resolution), and isn't
     * sent it again: it would go back to a window.
     */
    private fun askFullScreen(xServer: XServer, tries: Int = 30) {
        if (fullScreenAsked || closing || isFinishing || !fullScreenWanted()) return
        val name = exeName()
        if (name.isEmpty()) return
        var game: com.winlator.xserver.Window? = null
        var desktop: com.winlator.xserver.Window? = null
        fun area(w: com.winlator.xserver.Window?) = w?.let { it.width.toInt() * it.height.toInt() } ?: 0
        fun look(w: com.winlator.xserver.Window, parentIsGame: Boolean) {
            val isGame = w.className.contains(name, ignoreCase = true)
            if (w.attributes.isMapped) {
                if (isGame && !parentIsGame && area(w) > area(game)) game = w
                if (w.className.contains("explorer.exe", ignoreCase = true) && area(w) > area(desktop)) desktop = w
            }
            for (c in w.children) look(c, isGame)
        }
        val (gw, gh, dw, dh) = xServer.lock(XServer.Lockable.WINDOW_MANAGER).use {
            look(xServer.windowManager.rootWindow, false)
            val d = desktop
            listOf(
                game?.width?.toInt() ?: 0, game?.height?.toInt() ?: 0,
                d?.width?.toInt() ?: xServer.screenInfo.width.toInt(),
                d?.height?.toInt() ?: xServer.screenInfo.height.toInt(),
            )
        }
        // (Not yet its main window: none, a dialog, or a splash.)
        if (gw < 800 || gh < 450) {
            if (tries > 1) frame.postDelayed({ askFullScreen(xServer, tries - 1) }, 1_000)
            return
        }
        fullScreenAsked = true
        if (gw >= dw && gh >= dh) {
            Log.i(TAG, "the game's window is ${gw}x$gh, the desktop ${dw}x$dh: full screen already")
            return
        }
        Log.i(TAG, "the game's window is ${gw}x$gh, the desktop ${dw}x$dh: Alt+Enter (full screen)")
        thread(name = "ichioshi-full-screen", isDaemon = true) {
            xServer.injectKeyPress(com.winlator.xserver.XKeycode.KEY_ALT_L)
            Thread.sleep(60)
            xServer.injectKeyPress(com.winlator.xserver.XKeycode.KEY_ENTER)
            Thread.sleep(60)
            xServer.injectKeyRelease(com.winlator.xserver.XKeycode.KEY_ENTER)
            Thread.sleep(60)
            xServer.injectKeyRelease(com.winlator.xserver.XKeycode.KEY_ALT_L)
        }
    }

    /** The X screen's windows (all of them, each in its parent), in the
     * log: what a game's shown from, when it shows wrong. */
    private fun logWindows(xServer: XServer) {
        val lines = mutableListOf("ichioshi: the X screen's windows (${xServer.screenInfo.width}x${xServer.screenInfo.height}), " +
            "shown: ${display?.renderer?.fullscreenWindow?.joinToString(",") ?: "all"}")
        fun walk(w: com.winlator.xserver.Window, depth: Int, x: Int, y: Int, clip: IntArray) {
            if (lines.size > 200) return
            val outside = com.winlator.renderer.GLRenderer.outsideParent(x, y, w.width.toInt(), w.height.toInt(), clip[0], clip[1], clip[2], clip[3])
            lines += "  ".repeat(depth) + "${w.id} \"${w.className}\" at $x,$y ${w.width}x${w.height}" +
                (if (w.attributes.isMapped) "" else " (unmapped)") +
                (if (outside && w.attributes.isMapped) " (outside its parent: not drawn)" else "")
            val inner = intArrayOf(maxOf(clip[0], x), maxOf(clip[1], y), minOf(clip[2], x + w.width), minOf(clip[3], y + w.height))
            for (c in w.children) walk(c, depth + 1, x + c.x, y + c.y, inner)
        }
        xServer.lock(XServer.Lockable.WINDOW_MANAGER).use {
            val root = xServer.windowManager.rootWindow
            val screen = intArrayOf(0, 0, root.width.toInt(), root.height.toInt())
            for (w in root.children) walk(w, 1, w.x.toInt(), w.y.toInt(), screen)
        }
        for (line in lines) {
            Log.i(TAG, line)
            listen.call(line)
        }
    }

    /**
     * The game closed: the player too. Wine's desktop and services outlive
     * the game (they're what Wine's start is waited on), so the game's own
     * processes are watched: Windows programs from outside C:\windows (a
     * launcher's game counts). Once one has run and none has been left for
     * 2 seconds, the player closes (and Wine with it).
     */
    private fun watchGameExit() {
        thread(name = "ichioshi-exit", isDaemon = true) {
            var seen = false
            var goneSince = 0L
            while (!closing) {
                try {
                    // (Syncing: looked for often, to be closed at once.)
                    Thread.sleep(if (syncOnly && !seen) 200L else 1_000L)
                } catch (e: InterruptedException) {
                    return@thread
                }
                val now = System.currentTimeMillis()
                val program = gameProgram()
                if (program != null) {
                    // (Steam's cloud log from here: its sync after the game.)
                    if (steamApp > 0 && cloudMark < 0) cloudMark = cloudLog?.length() ?: 0L
                    if (syncOnly && !seen) closeForSync(program)
                    seen = true
                    gameSeen = true
                    if (firstSeenAt == 0L) firstSeenAt = now
                    lastSeenAt = now
                    goneSince = 0L
                } else if (seen) {
                    // (An installer's steps, one after another, with only
                    // Windows' own programs between them (cmd, msiexec):
                    // waited for longer, not taken for its end.)
                    val grace = if (installing) 15_000L else 2_000L
                    if (goneSince == 0L) goneSince = now
                    else if (now - goneSince >= grace) {
                        if (fexRejected && steamApp <= 0) {
                            retryWithBox64()
                            return@thread
                        }
                        if (steamApp > 0) {
                            afterSteamGame()
                            return@thread
                        }
                        Log.i(TAG, "the game exited: closing the player")
                        runOnUiThread { if (!closing) finish() }
                        return@thread
                    }
                }
            }
        }
    }

    /**
     * Its 32-bit code stopped at an instruction FEX wouldn't run (see
     * Emulator32): Box64 runs its 32-bit code from now on (its prefix keeps
     * it), and the game's started again, this screen made anew (the first
     * try's Wine stopped as it goes; its logs gone on from, not over).
     */
    private fun retryWithBox64() {
        if (!retrying.compareAndSet(false, true)) return
        val container = gameContainer ?: return runOnUiThread { finish() }
        Log.w(TAG, "starting the game again, its 32-bit code with Box64 (WOWBox64)")
        listen.call("ichioshi: FEX wouldn't run an instruction of the game's 32-bit code: starting it again with Box64 (WOWBox64)")
        try {
            container.emulator = Emulator32.BOX64
            container.saveData()
        } catch (e: Exception) {
            return fail("FEX, the phone's x86 emulator, couldn't run this game's code, and Box64 (the other one) couldn't be set for it.", e)
        }
        runOnUiThread {
            if (closing || isFinishing) return@runOnUiThread
            retried = true
            recreate()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(STATE_RETRIED, retried)
    }

    /** Whether a game's (a Windows program's from outside C:\windows) process runs. */
    private fun gameRunning(): Boolean = gameProgram() != null

    /** A running game's program (its Windows path; none: no game runs). */
    private fun gameProgram(): String? {
        val pids = File("/proc").list { _, name -> name.all { it.isDigit() } } ?: return null
        for (pid in pids) {
            val args = try {
                File("/proc/$pid/cmdline").readText().split('\u0000')
            } catch (e: Exception) {
                continue
            }
            // (Wine's programs run through the system's linker.)
            val program = (if (args.firstOrNull()?.endsWith("linker64") == true) args.getOrNull(1) else args.firstOrNull()) ?: ""
            val p = program.lowercase()
            val game = if (steamApp > 0) {
                // (A Steam game's: in Steam's library, as Steam started it.)
                "\\steamapps\\common\\" in p || p.startsWith("d:\\")
            } else {
                Regex("^[A-Za-z]:\\\\").containsMatchIn(program) && !p.startsWith("c:\\windows\\")
            }
            if (game) return program
        }
        return null
    }

    /**
     * Syncing: the game closed as soon as Steam started it (Steam has
     * downloaded its saves by then), before it reads or writes them.
     */
    private fun closeForSync(program: String) {
        val exe = program.substringAfterLast('\\')
        Log.i(TAG, "syncing: Steam started the game ($exe): closing it")
        try {
            display?.getxServer()?.winHandler?.exec("taskkill.exe /f /im \"$exe\"")
        } catch (e: Exception) {
            Log.w(TAG, "closing the game", e)
        }
    }

    /** Whether Steam's client (steam.exe) runs. */
    private fun steamClientRunning(): Boolean {
        val pids = File("/proc").list { _, name -> name.all { it.isDigit() } } ?: return false
        return pids.any { pid ->
            try {
                "\\steam\\steam.exe" in File("/proc/$pid/cmdline").readText().lowercase()
            } catch (e: Exception) {
                false
            }
        }
    }

    /** Whether Steam's client (or the game) still runs. */
    private fun steamRunning(): Boolean {
        val pids = File("/proc").list { _, name -> name.all { it.isDigit() } } ?: return false
        return gameRunning() || pids.any { pid ->
            val cmd = try {
                File("/proc/$pid/cmdline").readText().lowercase()
            } catch (e: Exception) {
                return@any false
            }
            "\\steam\\steam.exe" in cmd || "steamwebhelper" in cmd || "steamsetup.exe" in cmd
        }
    }

    /** `then` once Steam's client and the game have both ended (or the player closed). */
    private fun whenSteamGone(then: () -> Unit) {
        thread(name = "ichioshi-steam-wait", isDaemon = true) {
            while (!closing && steamRunning()) {
                try {
                    Thread.sleep(2_000)
                } catch (e: InterruptedException) {
                    return@thread
                }
            }
            if (!closing) then()
        }
    }

    /** How Steam's upload of the game's saves went. */
    private enum class Cloud { UPLOADED, UP_TO_DATE, CONFLICT, FAILED, NOT_SEEN, SKIPPED }

    /**
     * A Steam game ended: its saves uploaded to Steam Cloud, then Steam
     * asked to shut down (shut down or killed first, it uploads nothing).
     * Steam uploads them when it sees the game end; on the phone it doesn't
     * always (a game that crashed as it closed left Steam spinning: no
     * upload, and no shutdown when asked). Then it's restarted, without the
     * game: starting, Steam uploads what its last run didn't ("incomplete
     * sync after previous run"), which it does reliably. Its cloud log says
     * how each went. Back doesn't stop this; "Close without waiting" does.
     */
    private fun afterSteamGame() {
        if (savingSince != 0L || shutdownAsked != 0L) return
        savingSince = System.currentTimeMillis()
        val title = intent.getStringExtra(EXTRA_TITLE) ?: "a game"
        Log.i(TAG, "the game exited: waiting for Steam to upload its saves")
        runOnUiThread { coverWith("Saving to Steam Cloud…", skip = true) }
        GameService.say(this, title, "Saving to Steam Cloud…")
        var cloud = waitForCloud(maxOf(cloudMark, 0L), startWithin = 30_000, restarted = false)
        if (cloud == Cloud.NOT_SEEN && !closing && shutdownAsked == 0L) {
            val from = cloudLog?.length() ?: 0L
            if (restartSteam()) {
                runOnUiThread { coverWith("Steam didn't upload the saves when the game closed: restarting it to upload them…", skip = true) }
                cloud = waitForCloud(from, startWithin = 150_000, restarted = true)
            }
        }
        Log.i(TAG, "Steam Cloud, after the game: $cloud (in ${(System.currentTimeMillis() - savingSince) / 1000} s)")
        when (cloud) {
            Cloud.SKIPPED -> {}
            Cloud.UPLOADED -> steamShutdown("Saved to Steam Cloud. Closing Steam…")
            Cloud.UP_TO_DATE -> steamShutdown("Steam Cloud is up to date. Closing Steam…")
            Cloud.CONFLICT -> steamShutdown("Steam Cloud has other saves for it (from another device): Steam asks which to keep next time. Closing Steam…")
            Cloud.FAILED -> steamShutdown("Steam couldn't upload the saves (it tries again next time). Closing Steam…")
            Cloud.NOT_SEEN -> steamShutdown("Steam didn't upload the saves (it does the next time you play). Closing Steam…")
        }
    }

    /**
     * Steam closed (it ignores being asked, stuck as it is) and started
     * again without the game, by Ichioshi's script that started it (it
     * starts Steam again while C:\ichioshi\steam-again is there).
     */
    private fun restartSteam(): Boolean {
        val container = steamContainer ?: return false
        return try {
            File(SteamWindows.driveC(container), "ichioshi/steam-again").writeText("")
            steamStalledAt = 0L
            Log.i(TAG, "Steam didn't upload after the game: restarting it, without the game")
            display?.getxServer()?.winHandler?.exec("cmd.exe /c ${SteamWindows.KILL_BAT}")
            true
        } catch (e: Exception) {
            Log.w(TAG, "restarting Steam", e)
            false
        }
    }

    /**
     * Steam's upload of the game's saves, read from its cloud log (from
     * `from`): up to `startWithin` for it to start, then five minutes for
     * the upload. After the game, Steam saying it had stalled ends the wait
     * early (not started). Restarted, Steam first evaluates the game's
     * files: nothing to upload when no upload starts 10 seconds after.
     */
    private fun waitForCloud(from: Long, startWithin: Long, restarted: Boolean): Cloud {
        val log = cloudLog ?: return Cloud.NOT_SEEN
        var at = from
        val since = System.currentTimeMillis()
        var started = 0L
        var evaluated = 0L
        val pending = StringBuilder()
        while (!closing && shutdownAsked == 0L) {
            val now = System.currentTimeMillis()
            if (started == 0L) {
                if (now - since > startWithin) return Cloud.NOT_SEEN
                if (!restarted && steamStalledAt > savingSince - 15_000 && now - steamStalledAt > 5_000) return Cloud.NOT_SEEN
                if (restarted && evaluated != 0L && now - evaluated > 10_000) return Cloud.UP_TO_DATE
            } else if (now - started > 300_000) {
                return Cloud.FAILED
            }
            try {
                val length = log.length()
                // (A new log: Steam started again.)
                if (length < at) at = 0
                if (length > at) {
                    java.io.RandomAccessFile(log, "r").use { r ->
                        r.seek(at)
                        val bytes = ByteArray(minOf(length - at, 1L shl 20).toInt())
                        r.readFully(bytes)
                        at += bytes.size
                        pending.append(String(bytes, Charsets.UTF_8))
                    }
                    while (true) {
                        val end = pending.indexOf("\n")
                        if (end < 0) break
                        val line = pending.substring(0, end).trimEnd('\r')
                        pending.delete(0, end + 1)
                        when (SteamCloudLog.event(line, steamApp)) {
                            SteamCloudLog.Event.UPLOAD_STARTED -> if (started == 0L) {
                                started = now
                                Log.i(TAG, "Steam Cloud: uploading")
                            }
                            SteamCloudLog.Event.EVALUATED -> if (evaluated == 0L) evaluated = now
                            SteamCloudLog.Event.UPLOADING ->
                                runOnUiThread { if (shutdownAsked == 0L) coverWith("Uploading your saves to Steam Cloud…", skip = true) }
                            SteamCloudLog.Event.UPLOADED -> return Cloud.UPLOADED
                            SteamCloudLog.Event.CONFLICT -> return Cloud.CONFLICT
                            SteamCloudLog.Event.FAILED -> return Cloud.FAILED
                            null -> {}
                        }
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "Steam's cloud log", e)
            }
            try {
                Thread.sleep(500)
            } catch (e: InterruptedException) {
                return Cloud.SKIPPED
            }
        }
        return Cloud.SKIPPED
    }

    /**
     * Steam asked to shut down (it saves what it keeps: your sign-in, EULAs
     * you accepted); the player closes when it has (Wine's ended), or after
     * two minutes anyway.
     */
    private fun steamShutdown(said: String) {
        if (shutdownAsked != 0L) return
        shutdownAsked = System.currentTimeMillis()
        Log.i(TAG, "asking Steam to shut down ($said)")
        runOnUiThread { coverWith(said) }
        GameService.say(this, intent.getStringExtra(EXTRA_TITLE) ?: "a game", "Closing Steam…")
        try {
            display?.getxServer()?.winHandler?.exec("cmd.exe /c ${SteamWindows.SHUTDOWN_BAT}")
        } catch (e: Exception) {
            Log.w(TAG, "asking Steam to shut down", e)
        }
        thread(name = "ichioshi-steam-exit", isDaemon = true) {
            // Steam's client gone (2 seconds): shut down. (What's left of
            // its browser can keep Wine up: closed with it.)
            var goneSince = 0L
            while (!closing) {
                val now = System.currentTimeMillis()
                if (steamClientRunning()) {
                    goneSince = 0L
                } else if (goneSince == 0L) {
                    goneSince = now
                } else if (now - goneSince >= 2_000) {
                    Log.i(TAG, "Steam has shut down: closing the player")
                    runOnUiThread { if (!closing) finish() }
                    return@thread
                }
                // (Steam stuck, as it said: it won't; 15 seconds.)
                val limit = if (steamStalledAt > 0L) 15_000L else 120_000L
                if (now - shutdownAsked >= limit) break
                Thread.sleep(1_000)
            }
            if (!closing) {
                Log.i(TAG, "Steam didn't shut down: closing the player")
                runOnUiThread { if (!closing) finish() }
            }
        }
    }

    /**
     * A black cover with a line over the display (as before the game shows;
     * touches stop there), its line changed when it's already there; with
     * `skip`, a button to stop waiting for Steam Cloud.
     */
    private fun coverWith(text: String, skip: Boolean = false) {
        if (cover == null) {
            val line = TextView(this).apply {
                setTextColor(android.graphics.Color.LTGRAY)
                gravity = android.view.Gravity.CENTER
                textSize = 16f
                setPadding(96, 0, 96, 0)
            }
            val button = TextView(this).apply {
                this.text = "Close without waiting"
                setTextColor(android.graphics.Color.rgb(0x9b, 0x8c, 0xff))
                gravity = android.view.Gravity.CENTER
                textSize = 14f
                setPadding(64, 48, 64, 48)
                setOnClickListener {
                    Log.i(TAG, "not waiting for Steam Cloud")
                    thread(name = "ichioshi-steam-close", isDaemon = true) { steamShutdown("Closing Steam…") }
                }
            }
            val box = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = android.view.Gravity.CENTER
                setBackgroundColor(android.graphics.Color.BLACK)
                isClickable = true
                addView(line)
                addView(button)
            }
            frame.addView(box, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
            cover = box
            coverLine = line
            coverSkip = button
        }
        coverLine?.text = text
        coverSkip?.visibility = if (skip) View.VISIBLE else View.GONE
    }

    private fun toast(text: String) = runOnUiThread {
        android.widget.Toast.makeText(this, text, android.widget.Toast.LENGTH_LONG).show()
    }

    /**
     * Touch as a touch screen: the pointer goes where the finger is, a tap
     * clicks there (two fingers: a right click), a finger held still presses
     * there (and drags as it moves), a finger that slides only moves the
     * pointer. The press comes HOVER_MS after the pointer got there: a game
     * that sees what's under the mouse once a frame would otherwise get the
     * press before the pointer's new place, and take a tap for a move. The
     * button is held at least HOLD_MS, for games that look at it once a frame
     * (DirectInput's).
     */
    private var lastX = 0f
    private var lastY = 0f
    private var moved = 0f
    private var fingers = 0
    private var down = false
    private var downAt = 0L
    private var pressed: Pointer.Button? = null
    private var pressedAt = 0L
    /** When the last click's button comes up (the next press waits for it). */
    private var busyUntil = 0L
    private var pending: Runnable? = null

    private fun later(v: View, at: Long, run: () -> Unit): Runnable {
        val r = Runnable { run() }
        v.postDelayed(r, (at - android.os.SystemClock.uptimeMillis()).coerceAtLeast(0))
        return r
    }

    private fun cancelPending(v: View) {
        pending?.let { v.removeCallbacks(it) }
        pending = null
    }

    private fun pressNow(x: XServer, button: Pointer.Button) {
        x.injectPointerButtonPress(button)
        pressed = button
        pressedAt = android.os.SystemClock.uptimeMillis()
        busyUntil = pressedAt + HOLD_MS
    }

    private fun releaseHeld(x: XServer, v: View) {
        val button = pressed ?: return
        pressed = null
        val at = maxOf(android.os.SystemClock.uptimeMillis(), pressedAt + HOLD_MS)
        busyUntil = at
        later(v, at) { x.injectPointerButtonRelease(button) }
    }

    /** A click at the pointer: pressed at `at` (or once the last click is
     * done), released HOLD_MS later. */
    private fun clickAt(x: XServer, v: View, button: Pointer.Button, at: Long) {
        val pressAt = maxOf(at, busyUntil + GAP_MS)
        busyUntil = pressAt + HOLD_MS
        later(v, pressAt) { x.injectPointerButtonPress(button) }
        later(v, pressAt + HOLD_MS) { x.injectPointerButtonRelease(button) }
    }

    /**
     * Where a touch is on the X screen. The game's window is drawn stretched
     * to fill the screen (aspect kept, centered), not where it is: a touch
     * on it is mapped back into it.
     */
    private fun at(x: XServer, v: View, ex: Float, ey: Float): Pair<Int, Int> {
        val sw = x.screenInfo.width.toFloat()
        val sh = x.screenInfo.height.toFloat()
        // (Zoomed: the part of the screen shown.)
        var px = viewLeft + ex * sw / v.width.coerceAtLeast(1) / zoom
        var py = viewTop + ey * sh / v.height.coerceAtLeast(1) / zoom
        val w = display?.renderer?.fullscreenWindow
        if (w != null && w[2] > 0 && w[3] > 0) {
            val drawnH = minOf(sh, sw / w[2] * w[3])
            val drawnW = drawnH / w[3] * w[2]
            px = w[0] + (px - (sw - drawnW) / 2) * w[2] / drawnW
            py = w[1] + (py - (sh - drawnH) / 2) * w[3] / drawnH
        }
        return px.toInt() to py.toInt()
    }

    /** Pinch zoom: how far in (1: not), and the screen's point at the top left. */
    private var zoom = 1f
    private var viewLeft = 0f
    private var viewTop = 0f
    /** This touch zoomed or moved the view: no click from it. */
    private var viewing = false
    /** Where a pinch started: its fingers' distance and middle, and the view then. */
    private var pinchDistance = 0f
    private var pinchX = 0f
    private var pinchY = 0f
    private var pinchZoom = 1f
    private var pinchLeft = 0f
    private var pinchTop = 0f

    /** The view zoomed this far (1 to 4; near 1 is 1), at this point, kept on the screen. */
    private fun setView(x: XServer, z: Float, left: Float, top: Float) {
        val sw = x.screenInfo.width.toFloat()
        val sh = x.screenInfo.height.toFloat()
        zoom = z.coerceIn(1f, 4f).let { if (it < 1.03f) 1f else it }
        viewLeft = left.coerceIn(0f, sw - sw / zoom)
        viewTop = top.coerceIn(0f, sh - sh / zoom)
        display?.renderer?.setView(zoom, viewLeft, viewTop)
    }

    private fun touch(x: XServer, v: View, e: MotionEvent): Boolean {
        val slop = 2 * android.view.ViewConfiguration.get(v.context).scaledTouchSlop
        // (A point on the view, in the screen's pixels: unzoomed.)
        val toSw = x.screenInfo.width.toFloat() / v.width.coerceAtLeast(1)
        val toSh = x.screenInfo.height.toFloat() / v.height.coerceAtLeast(1)
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                cancelPending(v)
                lastX = e.x; lastY = e.y; moved = 0f; fingers = 1; down = true; viewing = false
                downAt = e.eventTime
                // Zoomed in: a slide moves the view; only a tap clicks.
                if (zoom > 1f) return true
                at(x, v, e.x, e.y).let { (px, py) -> x.injectPointerMove(px, py) }
                // Held still: pressed there (a drag, if it then moves).
                pending = later(v, maxOf(downAt + HOVER_MS, busyUntil + GAP_MS)) {
                    pending = null
                    if (down && fingers == 1 && moved <= slop && pressed == null) pressNow(x, Pointer.Button.BUTTON_LEFT)
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                fingers = maxOf(fingers, e.pointerCount)
                // Two fingers: a right click (tapped), or a pinch (moved): not a left press.
                cancelPending(v)
                if (pressed == Pointer.Button.BUTTON_LEFT) {
                    pressed = null
                    x.injectPointerButtonRelease(Pointer.Button.BUTTON_LEFT)
                }
                if (e.pointerCount == 2) {
                    pinchDistance = Math.hypot((e.getX(1) - e.getX(0)).toDouble(), (e.getY(1) - e.getY(0)).toDouble()).toFloat()
                    pinchX = (e.getX(0) + e.getX(1)) / 2
                    pinchY = (e.getY(0) + e.getY(1)) / 2
                    pinchZoom = zoom; pinchLeft = viewLeft; pinchTop = viewTop
                }
            }
            MotionEvent.ACTION_MOVE -> {
                if (e.pointerCount >= 2 && fingers >= 2 && pinchDistance > 0f) {
                    val d = Math.hypot((e.getX(1) - e.getX(0)).toDouble(), (e.getY(1) - e.getY(0)).toDouble()).toFloat()
                    val mx = (e.getX(0) + e.getX(1)) / 2
                    val my = (e.getY(0) + e.getY(1)) / 2
                    if (!viewing && (Math.abs(d - pinchDistance) > slop || Math.abs(mx - pinchX) + Math.abs(my - pinchY) > slop)) viewing = true
                    if (viewing) {
                        // Zoomed by how far the fingers spread; what was
                        // between them stays between them.
                        val z = pinchZoom * d / pinchDistance
                        val atX = pinchLeft + pinchX * toSw / pinchZoom
                        val atY = pinchTop + pinchY * toSh / pinchZoom
                        val shown = z.coerceIn(1f, 4f)
                        setView(x, z, atX - mx * toSw / shown, atY - my * toSh / shown)
                    }
                } else if (fingers == 1 && zoom > 1f) {
                    moved += Math.abs(e.x - lastX) + Math.abs(e.y - lastY)
                    if (moved > slop) viewing = true
                    if (viewing) setView(x, zoom, viewLeft - (e.x - lastX) * toSw / zoom, viewTop - (e.y - lastY) * toSh / zoom)
                    lastX = e.x; lastY = e.y
                } else if (fingers == 1) {
                    moved += Math.abs(e.x - lastX) + Math.abs(e.y - lastY)
                    lastX = e.x; lastY = e.y
                    at(x, v, e.x, e.y).let { (px, py) -> x.injectPointerMove(px, py) }
                    // Slid away before the press: only a move.
                    if (pressed == null && moved > slop) cancelPending(v)
                }
            }
            MotionEvent.ACTION_UP -> {
                down = false
                cancelPending(v)
                val now = android.os.SystemClock.uptimeMillis()
                when {
                    // (A pinch, or the view moved: not a click.)
                    viewing -> {}
                    fingers >= 2 -> clickAt(x, v, Pointer.Button.BUTTON_RIGHT, now)
                    pressed != null -> releaseHeld(x, v)
                    moved <= slop -> {
                        at(x, v, e.x, e.y).let { (px, py) -> x.injectPointerMove(px, py) }
                        clickAt(x, v, Pointer.Button.BUTTON_LEFT, maxOf(now, downAt + HOVER_MS))
                    }
                }
                fingers = 0
            }
            MotionEvent.ACTION_CANCEL -> {
                down = false
                cancelPending(v)
                releaseHeld(x, v)
                fingers = 0
            }
        }
        return true
    }

    override fun onPause() {
        super.onPause()
        display?.onPause()
    }

    /**
     * A small button (top left) that opens Android's keyboard; what's typed
     * goes to Wine (Steam's sign-in, a name a game asks for).
     */
    private fun addKeyboard(xServer: XServer) {
        val input = KeyInput(this) { e -> xServer.keyboard.onVirtualKeyEvent(e) }
        keyInput = input
        frame.addView(input, FrameLayout.LayoutParams(1, 1))
        val density = resources.displayMetrics.density
        val button = TextView(this).apply {
            text = "⌨"
            textSize = 20f
            setTextColor(Color.WHITE)
            gravity = Gravity.CENTER
            alpha = 0.45f
            background = android.graphics.drawable.GradientDrawable().apply {
                cornerRadius = 12 * density
                setColor(0x99000000.toInt())
            }
            contentDescription = "Keyboard"
            setOnClickListener {
                val imm = getSystemService(INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager
                if (input.shown) {
                    imm.hideSoftInputFromWindow(input.windowToken, 0)
                    input.shown = false
                } else {
                    input.requestFocus()
                    imm.showSoftInput(input, android.view.inputmethod.InputMethodManager.SHOW_IMPLICIT)
                    input.shown = true
                }
            }
        }
        val size = (40 * density).toInt()
        frame.addView(button, FrameLayout.LayoutParams(size, size).apply {
            gravity = Gravity.TOP or Gravity.START
            setMargins((8 * density).toInt(), (8 * density).toInt(), 0, 0)
        })
    }

    /** A hardware keyboard's keys, to Wine (Back and the volume keys stay Android's). */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val xServer = display?.getxServer()
        if (xServer != null && event.keyCode != KeyEvent.KEYCODE_BACK && !KeyEvent.isMediaSessionKey(event.keyCode) &&
            event.keyCode != KeyEvent.KEYCODE_VOLUME_UP && event.keyCode != KeyEvent.KEYCODE_VOLUME_DOWN &&
            xServer.keyboard.onKeyEvent(event)
        ) {
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    /**
     * What Android's keyboard types: each character as its key presses
     * (shift and all), Backspace and Enter too.
     */
    private class KeyInput(ctx: android.content.Context, val send: (KeyEvent) -> Unit) : View(ctx) {
        var shown = false
        private val keys = android.view.KeyCharacterMap.load(android.view.KeyCharacterMap.VIRTUAL_KEYBOARD)

        init {
            isFocusable = true
            isFocusableInTouchMode = true
        }

        override fun onCheckIsTextEditor() = true

        override fun onCreateInputConnection(info: android.view.inputmethod.EditorInfo): android.view.inputmethod.InputConnection {
            // (No suggestions or corrections: each key goes as it's typed.)
            info.inputType = android.text.InputType.TYPE_CLASS_TEXT or
                android.text.InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
                android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            info.imeOptions = android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                android.view.inputmethod.EditorInfo.IME_FLAG_NO_FULLSCREEN or
                android.view.inputmethod.EditorInfo.IME_ACTION_NONE
            return object : android.view.inputmethod.BaseInputConnection(this, false) {
                override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
                    type(text)
                    return true
                }

                override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                    repeat(maxOf(beforeLength, 1)) { tap(KeyEvent.KEYCODE_DEL) }
                    return true
                }

                override fun sendKeyEvent(event: KeyEvent): Boolean {
                    send(event)
                    return true
                }

                override fun performEditorAction(actionCode: Int): Boolean {
                    tap(KeyEvent.KEYCODE_ENTER)
                    return true
                }
            }
        }

        private fun tap(code: Int) {
            send(KeyEvent(KeyEvent.ACTION_DOWN, code))
            send(KeyEvent(KeyEvent.ACTION_UP, code))
        }

        private fun type(text: CharSequence) {
            for (ch in text) {
                if (ch == '\n') {
                    tap(KeyEvent.KEYCODE_ENTER)
                    continue
                }
                keys.getEvents(charArrayOf(ch))?.forEach(send)
            }
        }
    }

    /** Closing: how long the game ran said back (its time counted). */
    override fun finish() {
        val played = if (firstSeenAt > 0 && !syncOnly && !installing) (lastSeenAt - firstSeenAt) / 1000 else 0L
        setResult(RESULT_OK, android.content.Intent().putExtra(RESULT_PLAYED, played).putExtra(RESULT_DRIVE_C, driveC))
        super.finish()
    }

    override fun onResume() {
        super.onResume()
        display?.onResume()
    }

    /**
     * Steam's own logs (in its folder in the prefix, out of reach) copied
     * beside the Wine log, "ichioshi-steam-logs": the last 512 KB of each.
     */
    private fun copySteamLogs() {
        if (steamApp <= 0) return
        try {
            val container = ContainerManager(this).getContainerById("ichioshi-" + SteamWindows.CONTAINER) ?: return
            val logs = File(SteamWindows.steamDir(container), "logs")
            val to = File(logFile?.parentFile ?: return, "ichioshi-steam-logs").apply { mkdirs() }
            // (What's in its browser's folder: whether its program's there.)
            val cef = File(SteamWindows.steamDir(container), "bin/cef")
            File(to, "ichioshi-steam-browser-files.txt").writeText(
                cef.walkTopDown().maxDepth(2).filter { it.isFile && (it.name.endsWith(".exe") || it.name.endsWith(".dll")) }
                    .joinToString("\n") { "${it.relativeTo(cef).path}\t${it.length()}" }
                    .ifEmpty { "(nothing under bin/cef)" },
            )
            for (f in logs.listFiles().orEmpty().filter { it.isFile && it.name.endsWith(".txt") }) {
                java.io.RandomAccessFile(f, "r").use { r ->
                    val keep = minOf(r.length(), 512L * 1024)
                    r.seek(r.length() - keep)
                    val bytes = ByteArray(keep.toInt())
                    r.readFully(bytes)
                    File(to, f.name).writeBytes(bytes)
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "Steam's logs", e)
        }
    }

    /**
     * Back, a Steam game's. The game running: asked to close (as its
     * window's close button does: it may ask whether to quit), then Steam's
     * upload of its saves waited for (afterSteamGame); again: made to close.
     * Steam uploading the saves: waited for (killed, Steam uploads nothing).
     * Steam alone (before the game): asked to shut down (it saves your
     * sign-in, EULAs you accepted). Steam shutting down: closed at once.
     */
    private fun back() {
        if (steamApp <= 0 || environment == null) return finish()
        thread(name = "ichioshi-back", isDaemon = true) {
            val game = gameProgram()
            when {
                shutdownAsked != 0L -> runOnUiThread { finish() }
                savingSince != 0L -> toast("Saving your game to Steam Cloud first: Ichioshi closes when it's done.")
                game != null -> closeGame(game)
                steamRunning() -> steamShutdown("Closing Steam (saving what it keeps)…")
                else -> runOnUiThread { finish() }
            }
        }
    }

    /**
     * The game asked to close (Windows' taskkill: WM_CLOSE to its windows);
     * asked again, made to (Steam still uploads the saves it wrote).
     */
    private fun closeGame(program: String) {
        val exe = program.substringAfterLast('\\')
        val force = gameCloseAsked != 0L
        gameCloseAsked = System.currentTimeMillis()
        Log.i(TAG, "Back: asking the game ($exe) to close" + if (force) ", at once" else "")
        toast(if (force) "Closing the game…" else "Asking the game to close… (Back again closes it at once)")
        try {
            display?.getxServer()?.winHandler?.exec("taskkill.exe " + (if (force) "/f " else "") + "/im \"$exe\"")
        } catch (e: Exception) {
            Log.w(TAG, "closing the game", e)
        }
    }

    @Deprecated("Back on Android 12 and older")
    override fun onBackPressed() = back()

    override fun onDestroy() {
        closing = true
        GameService.stop(this)
        copySteamLogs()
        logcat?.destroy()
        try {
            display?.getxServer()?.winHandler?.stop()
        } catch (e: Throwable) {
            Log.w(TAG, "stopping the window handler", e)
        }
        com.winlator.core.ProcessHelper.removeDebugCallback(listen)
        synchronized(lastLines) { log?.close(); log = null }
        try {
            environment?.stopEnvironmentComponents()
        } catch (e: Throwable) {
            Log.w(TAG, "stopping", e)
        }
        super.onDestroy()
    }
}
