package app.ichioshi.games.compat;

/** GameNative's Steam client bootstrap (Steam's games aren't run here yet). */
public final class SteamBootstrap {
    public static int start(Object context, Object libPath, Object home, Object master, Object service,
                            Object extra, Object account, Object token, long steamId) { return -1; }
    public static void prepareApp(int appId) {}
    private SteamBootstrap() {}
}
