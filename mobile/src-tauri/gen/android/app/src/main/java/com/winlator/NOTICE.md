# The game runtime (com.winlator)

This folder is GameNative's runtime for running Windows games on Android
(github.com/utkarshdalal/GameNative, at commit
16bc89211bbc9649281e8fd80a83edad8a536ab5), itself built on Winlator
(github.com/brunodev85/winlator): its X server, its connector and shared
memory, its renderer, its container, contents and launcher. Both are
GPL-3.0, and so is Ichioshi (see LICENSE at the top of the project).

Ichioshi's changes: what the runtime asked of GameNative's app is answered by
`app.ichioshi.games.compat` (stand-ins); its on-screen controls and touchpad
are stand-ins (`widget/InputControlsView.java`, `widget/TouchpadView.java`);
native libraries load from where Ichioshi downloads them
(`app.ichioshi.games.NativeLibs`); the guest's paths name Ichioshi's package;
GameNative's closed-source shims (libredirect, the KGSL shim) are neither
downloaded nor preloaded.

Nothing of the runtime's own parts is shipped in the app: GameNative's
native libraries (from its repository on GitHub, at the commit above), its
Linux image and Wine prefix patterns (from downloads.gamenative.app, the only
place they're published), Proton, FEX and DXVK (GameNative's releases on
GitHub) and the Turnip driver (K11MCH1/AdrenoToolsDrivers on GitHub) are
downloaded the first time a game's played (`app.ichioshi.games.RuntimeParts`).
