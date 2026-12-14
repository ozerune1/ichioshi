package app.ichioshi.games

import android.content.ContentUris
import android.content.Context
import android.provider.MediaStore
import android.util.Log
import java.io.File

/**
 * The phone's shared storage (the Ichioshi folder): Android keeps a media
 * store row for each file Ichioshi makes there. Deleted where Android
 * didn't see it (some file managers, a computer over USB), the row stays,
 * and making a file of that name again fails: "open failed: EEXIST (File
 * exists)". Those rows of Ichioshi's own, for files no longer there, are
 * forgotten.
 */
object SharedStorage {
    private const val TAG = "IchioshiStorage"

    /** Rows for files under `dir` that are gone: forgotten (how many). */
    fun forgetGone(ctx: Context, dir: File): Int {
        val uri = MediaStore.Files.getContentUri("external")
        var gone = 0
        try {
            @Suppress("DEPRECATION")
            val data = MediaStore.MediaColumns.DATA
            ctx.contentResolver.query(
                uri,
                arrayOf(MediaStore.MediaColumns._ID, data),
                "$data LIKE ?",
                arrayOf(dir.path.trimEnd('/') + "/%"),
                null,
            )?.use { c ->
                while (c.moveToNext()) {
                    val path = c.getString(1) ?: continue
                    if (File(path).exists()) continue
                    gone += ctx.contentResolver.delete(ContentUris.withAppendedId(uri, c.getLong(0)), null, null)
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "the media store under $dir", e)
        }
        if (gone > 0) Log.i(TAG, "forgot $gone files no longer under $dir")
        return gone
    }

    /** Whether a failure is that one ("EEXIST"). */
    fun isStale(e: Throwable): Boolean =
        generateSequence(e) { it.cause }.any { it.message.orEmpty().contains("EEXIST") }
}
