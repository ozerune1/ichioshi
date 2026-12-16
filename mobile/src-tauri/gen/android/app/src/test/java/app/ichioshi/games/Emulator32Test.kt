package app.ichioshi.games

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class Emulator32Test {
    @Test
    fun aGameStoppedAtAnInstructionFexWontRunIn32BitCode() {
        // (As Wine's debugger said it of a visual novel's engine, at an AVX instruction.)
        assertTrue(Emulator32.rejected("Unhandled exception: illegal instruction in wow64 32-bit code (0x1015a559)."))
        assertTrue(Emulator32.rejected("0124:Unhandled exception: illegal instruction in wow64 32-bit code (0x0040a000)."))
    }

    @Test
    fun otherCrashesAreNotIt() {
        // (64-bit code is FEX's whichever runs the 32-bit code: no other to try.)
        assertFalse(Emulator32.rejected("Unhandled exception: illegal instruction in 64-bit code (0x14000a000)."))
        assertFalse(Emulator32.rejected("Unhandled exception: page fault on read access to 0x00000000 in wow64 32-bit code (0x0040a000)."))
        // (Its own line as it crashes: Wine's debugger's follows, which says which code.)
        assertFalse(Emulator32.rejected("wine: Unhandled illegal instruction at address 1015A559 (thread 0124), starting debugger..."))
        assertFalse(Emulator32.rejected("0124:warn:seh:dispatch_exception EXCEPTION_ILLEGAL_INSTRUCTION exception (code=c000001d) raised"))
    }

    @Test
    fun box64sAvxOnlyForBox64() {
        assertTrue(Emulator32.isFex("FEXCore"))
        assertTrue(Emulator32.isFex("fexcore"))
        assertTrue(Emulator32.isFex(""))
        assertFalse(Emulator32.isFex(Emulator32.BOX64))
        assertEquals(emptyMap<String, String>(), Emulator32.vars("FEXCore"))
        assertEquals(mapOf("BOX64_AVX" to "2"), Emulator32.vars(Emulator32.BOX64))
    }
}
