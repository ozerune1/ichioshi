package app.ichioshi.games

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

class RetriesTest {
    @Test
    fun waitsGrowThenItsGivenUp() {
        val r = Retries()
        val waits = (1..10).map { r.after(false) }
        assertEquals(listOf(5L, 10, 20, 40, 80, 160, 300, 300, 300, 300).map { it * 1000 }, waits)
        assertNull("ten failures in a row that got nowhere", r.after(false))
    }

    @Test
    fun aTryThatGotFurtherStartsTheCountOver() {
        val r = Retries()
        repeat(9) { r.after(false) }
        assertEquals(5_000L, r.after(true))
        repeat(9) { r.after(false) }
        assertNull(r.after(false))
    }

    @Test
    fun theConnectionsFailuresPass() {
        assertTrue(Retries.passing(SocketTimeoutException("Read timed out")))
        assertTrue(Retries.passing(IOException("Couldn't reach Steam", UnknownHostException("cdn.example"))))
        assertTrue(Retries.passing(RuntimeException("a chunk failed", java.net.SocketException("Connection reset"))))
        assertTrue(Retries.passing(IOException("https://dl.example/x.tzst returned HTTP 503")))
        assertTrue(Retries.passing(IOException("Valve's server returned HTTP 429")))
    }

    @Test
    fun refusalsAndTheDiskDont() {
        assertFalse(Retries.passing(IOException("https://dl.example/x.tzst returned HTTP 404")))
        assertFalse(Retries.passing(IOException("Sign in to Steam first (More › Lists)")))
        assertFalse(Retries.passing(IOException("Steam didn't sign you in (InvalidPassword)")))
        assertFalse(Retries.passing(IOException("write failed: ENOSPC (No space left on device)")))
        assertFalse(Retries.passing(IllegalStateException("App 10 is not available from this account")))
    }

    @Test
    fun waitsSaid() {
        assertEquals("in 5 s", Retries.saidWait(5_000))
        assertEquals("in 80 s", Retries.saidWait(80_000))
        assertEquals("in 3 min", Retries.saidWait(160_000))
        assertEquals("in 5 min", Retries.saidWait(300_000))
    }
}
