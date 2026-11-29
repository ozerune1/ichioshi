package app.ichioshi.games.compat;

/** GameNative's FEX code maps (not captured here). */
public final class FexCodeMaps {
    public static boolean captureEnabled(Object context, Object contents, Object container) { return false; }
    public static boolean indirectBranchesEnabled() { return false; }
    private FexCodeMaps() {}
}
