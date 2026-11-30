package app.ichioshi.games

import android.content.Context
import android.util.Log
import kotlinx.coroutines.Job
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/**
 * Steam downloads on the phone, by the visual novel they're for: started
 * and cancelled as the app's core asks, and how each is going told back to
 * it (polled, so it carries on with the screen off).
 */
object SteamJobs {
    class State(val id: Int, val app: Int, val download: SteamPhone.Download) {
        @Volatile var done = false
        @Volatile var error: String? = null
        @Volatile var exe = ""
        @Volatile var args = ""
        @Volatile var workingDir = ""
        @Volatile var dir = ""
    }

    private val jobs = ConcurrentHashMap<Int, State>()

    /** The phone's own log while Steam downloads, beside the visual novel's
     * folders: ichioshi-steam-logcat.log (a crash too, as Android reports
     * it, and as Ichioshi does before the app goes). */
    @Volatile private var logcat: Process? = null
    @Volatile private var crashTo: File? = null

    private fun record(folder: File) {
        if (logcat?.isAlive == true) return
        try {
            folder.mkdirs()
            val f = File(folder, "ichioshi-steam-logcat.log")
            logcat = ProcessBuilder("logcat", "-v", "threadtime", "-T", "1")
                .redirectErrorStream(true)
                .redirectOutput(f)
                .start()
            crashTo = f
        } catch (e: Exception) {
            Log.w(TAG, "no logcat", e)
        }
        if (!handling) {
            handling = true
            val before = Thread.getDefaultUncaughtExceptionHandler()
            Thread.setDefaultUncaughtExceptionHandler { t, e ->
                Log.e(TAG, "Ichioshi crashed in ${t.name}", e)
                try {
                    crashTo?.appendText("\nIchioshi crashed in ${t.name}: ${Log.getStackTraceString(e)}\n")
                } catch (_: Exception) {}
                before?.uncaughtException(t, e)
            }
        }
    }

    @Volatile private var handling = false
    private const val TAG = "IchioshiSteam"

    fun start(ctx: Context, id: Int, app: Int, dir: String) {
        if (jobs[id]?.done == false) return
        val s = State(id, app, SteamPhone.Download(Job()))
        s.dir = dir
        jobs[id] = s
        val context = ctx.applicationContext
        File(dir).parentFile?.parentFile?.let { record(it) }
        thread(name = "steam-download-$app") {
            try {
                Log.i(TAG, "downloading app $app into $dir")
                SteamPhone.download(context, app, File(dir), s.download)
                Log.i(TAG, "downloaded app $app")
                val (exe, args, working) = SteamPhone.launch(app)
                    ?: throw IOException("Steam doesn't say how the game starts")
                Log.i(TAG, "app $app starts with $exe $args (in $working)")
                s.exe = exe
                s.args = args
                s.workingDir = working
            } catch (e: Throwable) {
                Log.e(TAG, "downloading $app", e)
                s.error = if (s.download.job.isCancelled) "cancelled"
                else generateSequence(e) { it.cause }.mapNotNull { it.message }.firstOrNull() ?: e.toString()
            } finally {
                s.done = true
                if (jobs.values.all { it.done }) {
                    logcat?.destroy()
                    logcat = null
                }
            }
        }
    }

    fun cancel(id: Int) {
        jobs[id]?.download?.job?.cancel()
    }

    /** How each is going; finished ones are said once, then forgotten. */
    fun state(): JSONObject {
        val list = JSONArray()
        for (s in jobs.values) {
            list.put(JSONObject().apply {
                put("id", s.id)
                put("fraction", s.download.fraction.toDouble())
                put("status", s.download.status)
                put("done", s.done)
                put("error", s.error ?: JSONObject.NULL)
                put("exe", s.exe)
                put("args", s.args)
                put("working_dir", s.workingDir)
                put("dir", s.dir)
            })
            if (s.done) jobs.remove(s.id)
        }
        return JSONObject().put("jobs", list)
    }
}
