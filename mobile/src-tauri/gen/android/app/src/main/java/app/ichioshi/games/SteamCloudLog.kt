package app.ichioshi.games

/**
 * Steam's cloud log (logs/cloud_log.txt), read for one game's sync after it
 * ends: Steam uploads its saves when it sees the game end ("Starting sync
 * (up,AC Exit,)", the files it uploads, then "Upload complete, result OK";
 * "Upload complete in build list" when there was nothing new), or can't (a
 * conflict with Steam Cloud's saves, a failure). Shut down or killed before
 * that, it uploads nothing (it does at its next start).
 */
object SteamCloudLog {
    enum class Event { STARTED, UPLOADING, UPLOADED, CONFLICT, FAILED }

    private val FAILED = Regex("(?i)\\b(upload|sync) failed|failed to (upload|sync)")

    /** What a line of the log says of the app's sync (none: nothing). */
    fun event(line: String, app: Int): Event? {
        if ("[AppID $app]" !in line) return null
        return when {
            "Upload complete" in line ->
                if ("result OK" in line || "in build list" in line) Event.UPLOADED else Event.FAILED
            line.contains("conflict", ignoreCase = true) -> Event.CONFLICT
            FAILED.containsMatchIn(line) -> Event.FAILED
            "AC Exit" in line || "AutoCloud on exit" in line -> Event.STARTED
            "Need to upload file" in line || "HTTP upload for file" in line -> Event.UPLOADING
            else -> null
        }
    }
}
