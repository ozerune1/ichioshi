package app.ichioshi.games

import android.content.Context
import java.io.File

/**
 * The game runtime's native libraries (GameNative's, GPL-3.0): downloaded
 * with the runtime's other parts, not shipped in the app, and loaded from
 * where they were put.
 */
object NativeLibs {
    @Volatile private var root: File? = null

    /** Where they are (the runtime's own folder). */
    @JvmStatic
    fun dir(context: Context): String {
        val d = root ?: File(context.filesDir, "runtime/lib").also { root = it }
        return d.absolutePath
    }

    @JvmStatic
    fun setDir(context: Context) {
        root = File(context.filesDir, "runtime/lib")
    }

    /** `lib<name>.so`: the downloaded one (read-only: Android 14 and later
     * won't load native code from a file the app can still write), else
     * one in the app. */
    @JvmStatic
    fun load(name: String) {
        val file = root?.let { File(it, "lib$name.so") }
        if (file != null && file.isFile) {
            if (file.canWrite()) file.setReadOnly()
            System.load(file.absolutePath)
        } else {
            System.loadLibrary(name)
        }
    }
}
