package app.ichioshi.games.compat;

import android.view.Surface;

/** GameNative's gamescope display (not used here: the X server draws). */
public final class GameNativeDrm {
    public static final int E_NO_SESSION = -1;
    public static int nativeRetargetSurface(Surface surface, int width, int height) { return E_NO_SESSION; }
    public static int nativeStart(String name, Surface surface, int width, int height) { return E_NO_SESSION; }
    public static String nativeScanoutLayout() { return "bgra"; }
    private GameNativeDrm() {}
}
