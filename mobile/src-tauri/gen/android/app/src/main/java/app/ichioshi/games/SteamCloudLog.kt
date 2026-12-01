package app.ichioshi.games

/**
 * Steam's cloud log (logs/cloud_log.txt), read for one game's upload: when
 * Steam sees the game end ("Starting sync (up,AC Exit,)", the files it
 * uploads, then "Upload complete, result OK"; "Upload complete in build
 * list" when there was nothing new), or, when it didn't then, as it starts
 * next ("Eval complete" for the game's files, then "Starting sync (up,)");
 * or it can't (a conflict with Steam Cloud's saves, a failure).
 */
object SteamCloudLog {
    enum class Event { UPLOAD_STARTED, EVALUATED, UPLOADING, UPLOADED, CONFLICT, FAILED }

    private val FAILED = Regex("(?i)\\b(upload|sync) failed|failed to (upload|sync)")

    /** What a line of the log says of the app's sync (none: nothing). */
    fun event(line: String, app: Int): Event? {
        if ("[AppID $app]" !in line) return null
        return when {
            "Upload complete" in line ->
                if ("result OK" in line || "in build list" in line) Event.UPLOADED else Event.FAILED
            line.contains("conflict", ignoreCase = true) -> Event.CONFLICT
            FAILED.containsMatchIn(line) || "Job Canceled" in line -> Event.FAILED
            "Starting sync (" in line ->
                if ("AC Exit" in line || "(up," in line || ",up," in line) Event.UPLOAD_STARTED else null
            "Eval complete" in line -> Event.EVALUATED
            "Need to upload file" in line || "HTTP upload for file" in line -> Event.UPLOADING
            else -> null
        }
    }
}
