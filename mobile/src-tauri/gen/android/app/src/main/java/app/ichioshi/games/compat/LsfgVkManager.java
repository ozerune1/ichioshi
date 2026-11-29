package app.ichioshi.games.compat;

/** GameNative's frame generation (not used here: visual novels). */
public final class LsfgVkManager {
    public static boolean isSupported(Object container) { return false; }
    public static void ensureRuntimeInstalled(Object context, Object container) {}
    public static void writeConfig(Object container) {}
    public static void disableLayer(Object container) {}
    public static boolean isArmed(Object container) { return false; }
    public static void applyLaunchEnv(Object container, Object envVars) {}
    public static void prepareNativeCache(Object context, Object container) {}
    private LsfgVkManager() {}
}
