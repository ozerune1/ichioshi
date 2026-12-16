package app.ichioshi.games

/**
 * What runs a game's 32-bit x86 code, a container's "emulator": FEX
 * (libwow64fex.dll, Wine's WoW64 module; the default), or Box64's (WOWBox64,
 * wowbox64.dll). (Its 64-bit code is FEX's either way: ARM64EC.)
 *
 * FEX up to 2611 doesn't run AVX in WoW64 (32-bit) code: it turns it off
 * there, Wine's WoW64 context then having no room for AVX's registers
 * (FEX 2612 runs it, with a Wine that has). A game can still take AVX code
 * (2611's IsProcessorFeaturePresent answers from CPUID, not from AVX being
 * off there) and stop at its first instruction: "illegal instruction in
 * wow64 32-bit code", as Wine's debugger says. Box64 runs AVX (BOX64_AVX 2,
 * Box64's own default on ARM).
 */
object Emulator32 {
    const val FEX = "FEXCore"
    const val BOX64 = "Box64"

    /** Wine's debugger's line for a 32-bit instruction its emulator couldn't run. */
    private val REJECTED = Regex("(?i)unhandled exception: illegal instruction in wow64 32-bit code")

    /** Whether Wine's line says the game stopped at a 32-bit instruction its emulator wouldn't run. */
    fun rejected(line: String): Boolean = REJECTED.containsMatchIn(line)

    /** Whether it's FEX's (as a container names it). */
    fun isFex(emulator: String?): Boolean = emulator.isNullOrEmpty() || emulator.equals(FEX, ignoreCase = true)

    /**
     * Its settings for a launch (over the launcher's presets, which turn
     * Box64's AVX off): Box64's AVX on, a game sent to it having needed it.
     */
    fun vars(emulator: String?): Map<String, String> =
        if (isFex(emulator)) emptyMap() else mapOf("BOX64_AVX" to "2")
}
