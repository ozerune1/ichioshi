package app.ichioshi.games

import app.ichioshi.games.SteamCloudLog.Event
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SteamCloudLogTest {
    private fun read(lines: String, app: Int = 4242) =
        lines.trimIndent().lines().mapNotNull { SteamCloudLog.event(it, app) }

    @Test
    fun anUploadAfterTheGame() {
        val log = """
            [2026-01-02 10:00:00] [AppID 4242] Starting sync (up,AC Exit,)
            [2026-01-02 10:00:00] [AppID 4242] Running AutoCloud on exit. Looking for new and updated files
            [2026-01-02 10:00:01] [AppID 4242] Need to upload file save01.dat
            [2026-01-02 10:00:01] [AppID 4242] HTTP upload for file 'save01.dat' beginning . . .
            [2026-01-02 10:00:02] [AppID 4242] Upload complete, result OK
        """
        assertEquals(listOf(Event.UPLOAD_STARTED, Event.UPLOADING, Event.UPLOADING, Event.UPLOADED), read(log))
    }

    @Test
    fun anUploadAsSteamStartsAfterAMissedOne() {
        val log = """
            [2026-01-02 10:00:00] [AppID 4242] Starting sync (eval,)
            [2026-01-02 10:00:00] [AppID 4242] AutoCloud detected incomplete sync after previous run
            [2026-01-02 10:00:00] [AppID 4242] Running AutoCloud on exit. Looking for new and updated files
            [2026-01-02 10:00:00] [AppID 4242] Need to upload file save01.dat
            [2026-01-02 10:00:00] [AppID 4242] Eval complete
            [2026-01-02 10:00:01] [AppID 4242] Starting sync (up,)
            [2026-01-02 10:00:01] [AppID 4242] Upload batch initiated, ID: 1, ChangeNumber: 2, App Build ID: 3
            [2026-01-02 10:00:02] [AppID 4242] Upload complete, result OK
            [2026-01-02 10:00:03] [AppID 4242] Starting sync (AC Launch,down,)
            [2026-01-02 10:00:03] [AppID 4242] Download complete in build list
        """
        assertEquals(listOf(Event.UPLOADING, Event.EVALUATED, Event.UPLOAD_STARTED, Event.UPLOADED), read(log))
        assertEquals(listOf(Event.FAILED), read("[2026-01-02 10:00:02] [AppID 4242] Job Canceled"))
    }

    @Test
    fun nothingNewToUpload() {
        assertEquals(listOf(Event.UPLOADED), read("[2026-01-02 10:00:02] [AppID 4242] Upload complete in build list"))
    }

    @Test
    fun conflictsAndFailures() {
        assertEquals(
            listOf(Event.CONFLICT, Event.FAILED, Event.FAILED),
            read(
                """
                [2026-01-02 10:00:00] [AppID 4242] Sync conflict for file save01.dat
                [2026-01-02 10:00:00] [AppID 4242] Upload complete, result Timeout
                [2026-01-02 10:00:00] [AppID 4242] Upload failed in build list
                """,
            ),
        )
    }

    @Test
    fun otherAppsAndOtherLinesIgnored() {
        assertNull(SteamCloudLog.event("[2026-01-02 10:00:00] [AppID 7] Upload complete in build list", 4242))
        assertNull(SteamCloudLog.event("[2026-01-02 10:00:00] [AppID 42420] Upload complete, result OK", 4242))
        assertNull(SteamCloudLog.event("[2026-01-02 10:00:00] [AppID 4242] File is in sync save01.dat", 4242))
        assertNull(SteamCloudLog.event("[2026-01-02 10:00:00] [Roaming Config] PerformSyncCloud - all sync'd up", 4242))
    }
}
