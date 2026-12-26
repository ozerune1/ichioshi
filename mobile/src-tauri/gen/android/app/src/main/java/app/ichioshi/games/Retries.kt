package app.ichioshi.games

import java.io.IOException
import java.util.concurrent.TimeoutException

/**
 * How a download that failed for a passing reason (see [passing]) is tried
 * again, as the app's core does it: after 5 seconds, then twice as long
 * each time, up to five minutes; given up after 10 failures in a row that
 * got none of it further (about half an hour without getting anywhere). A
 * try that got further starts the count over: a long download over a
 * connection that keeps dropping goes on for as long as it gets somewhere.
 */
class Retries(private val firstMs: Long = 5_000, private val mostMs: Long = 300_000) {
    private var failed = 0

    /** A try failed, having got further or not: how long to wait before the next (null: give up). */
    fun after(gotFurther: Boolean): Long? {
        if (gotFurther) failed = 0
        failed++
        if (failed > LIMIT) return null
        return minOf(firstMs shl minOf(failed - 1, 16), mostMs)
    }

    companion object {
        /** Failures in a row (none getting further) it's given up after. */
        const val LIMIT = 10

        private val ANSWERED = Regex("""returned HTTP (\d{3})""")
        private val NOT_PASSING = Regex("""(?i)no space left|ENOSPC|EACCES|EROFS|read-only file system|permission denied|sign (you )?in""")

        /**
         * Whether a download that failed so is worth trying again by itself:
         * the connection dropped, stalled or couldn't be made, or a server
         * was busy or down a while (408, 429, 5xx). Not a refusal (a sign-in
         * wanted, the file not there), nor the disk.
         */
        fun passing(e: Throwable): Boolean {
            val chain = generateSequence(e) { it.cause }.take(16).toList()
            val said = chain.mapNotNull { it.message }.joinToString(" · ")
            if (NOT_PASSING.containsMatchIn(said)) return false
            ANSWERED.find(said)?.let { m ->
                val code = m.groupValues[1].toInt()
                return code == 408 || code == 425 || code == 429 || (code in 500..599 && code != 501 && code != 505 && code != 509)
            }
            return chain.any {
                it is IOException || it is TimeoutException ||
                    it.javaClass.name == "kotlinx.coroutines.TimeoutCancellationException"
            }
        }

        /** "in 5 s", "in 2 min": a wait, said. */
        fun saidWait(ms: Long): String {
            val secs = maxOf(ms / 1000, 1)
            return if (secs < 90) "in $secs s" else "in ${(secs + 59) / 60} min"
        }

        /** The first thing said of a failure (its message, or its causes'). */
        fun why(e: Throwable): String =
            generateSequence(e) { it.cause }.take(16).mapNotNull { it.message }.firstOrNull() ?: e.toString()
    }
}
