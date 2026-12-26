package app.ichioshi.games

import android.content.Context
import android.util.Log
import com.winlator.container.Container
import com.winlator.core.TarCompressorUtils
import com.winlator.core.WineRegistryEditor
import java.io.File

/**
 * Windows components that games use and Wine's own stand-ins don't do as
 * well: Microsoft's, from GameNative's download server, in each game's
 * Windows, as GameNative puts them in all of its games' by default (its
 * Container.DEFAULT_WINCOMPONENTS): Direct3D helper libraries (D3DX, the shader
 * compiler), DirectSound, the Visual C++ 2010 runtime and the Windows Media
 * decoders (a game's opening movie).
 */
object WinComponents {
    private const val TAG = "IchioshiGame"
    private const val GN = "https://downloads.gamenative.app/wincomponents"

    /** Each, with what it's called on screen and its DLLs (the ones Wine
     * takes Microsoft's of; GameNative's wincomponents.json). */
    private class Component(val id: String, val what: String, val dlls: List<String>)

    private val COMPONENTS = listOf(
        Component(
            "direct3d", "Direct3D helper libraries",
            (33..43).map { "d3dcompiler_$it" } +
                listOf("d3dcompiler_46", "d3dcompiler_47", "d3dcsx_42", "d3dcsx_43", "d3dx10") +
                (33..43).map { "d3dx10_$it" } + listOf("d3dx11_42", "d3dx11_43") +
                (24..43).map { "d3dx9_$it" },
        ),
        Component("directsound", "DirectSound", listOf("dsound")),
        Component("vcrun2010", "Visual C++ 2010", listOf("msvcp100", "msvcr100", "vcomp100", "atl100", "mfc100", "mfc100u")),
        Component("wmdecoder", "the Windows Media decoders", listOf("wmvcore", "wmasf", "wmadmod", "wmvdecod")),
    )

    /**
     * The components in a game's Windows (once each), and Wine told to use
     * them: what goes in WINEDLLOVERRIDES (its own registry doesn't exist
     * until Wine has first started).
     */
    fun install(context: Context, container: Container, windows: File, say: RuntimeParts.Say): String {
        val done = container.getExtra("ichioshiComponents").split(',').filter { it.isNotEmpty() }.toMutableSet()
        for (c in COMPONENTS) {
            if (c.id in done) continue
            try {
                val file = File(RuntimeParts.root(context), "downloads/wincomponent-${c.id}.tzst")
                RuntimeParts.download("$GN/${c.id}.tzst", file) { say.say("Downloading ${c.what}…", it) }
                say.say("Installing ${c.what}…", null)
                if (!TarCompressorUtils.extract(TarCompressorUtils.Type.ZSTD, file, windows)) {
                    throw java.io.IOException("couldn't unpack ${c.id}")
                }
                done += c.id
                container.putExtra("ichioshiComponents", done.joinToString(","))
            } catch (e: Exception) {
                Log.w(TAG, "the Windows component ${c.id}", e)
            }
        }
        registry(container, done)
        return COMPONENTS.filter { it.id in done }.flatMap { it.dlls }.joinToString(",")
    }

    /** Their registry entries (GameNative's WineUtils.setWinComponentRegistryKeys),
     * once Wine has made its registry. */
    private fun registry(container: Container, done: Set<String>) {
        val system = File(container.rootDir, ".wine/system.reg")
        if (!system.isFile || container.getExtra("ichioshiComponentKeys") == done.sorted().joinToString(",")) return
        try {
            WineRegistryEditor(system).use { r ->
                if ("directsound" in done) {
                    val filter = "02000000000080000100000000000000307069330200000000000000010000000000000000000000" +
                        "307479330000000038000000480000006175647300001000800000aa00389b710100000000001000800000aa00389b71"
                    for (key in listOf(
                        "Software\\Classes\\CLSID\\{083863F1-70DE-11D0-BD40-00A0C911CE86}\\Instance\\{E30629D1-27E5-11CE-875D-00608CB78066}",
                        "Software\\Classes\\Wow6432Node\\CLSID\\{083863F1-70DE-11D0-BD40-00A0C911CE86}\\Instance\\{E30629D1-27E5-11CE-875D-00608CB78066}",
                    )) {
                        r.setStringValue(key, "CLSID", "{E30629D1-27E5-11CE-875D-00608CB78066}")
                        r.setHexValue(key, "FilterData", filter)
                        r.setStringValue(key, "FriendlyName", "Wave Audio Renderer")
                    }
                }
                if ("wmdecoder" in done) {
                    r.setStringValue(
                        "Software\\Classes\\Wow6432Node\\CLSID\\{2EEB4ADF-4578-4D10-BCA7-BB955F56320A}\\InprocServer32",
                        null, "C:\\windows\\system32\\wmadmod.dll",
                    )
                    r.setStringValue(
                        "Software\\Classes\\Wow6432Node\\CLSID\\{82D353DF-90BD-4382-8BC2-3F6192B76E34}\\InprocServer32",
                        null, "C:\\windows\\system32\\wmvdecod.dll",
                    )
                }
            }
            container.putExtra("ichioshiComponentKeys", done.sorted().joinToString(","))
        } catch (e: Exception) {
            Log.w(TAG, "the Windows components' registry", e)
        }
    }
}
