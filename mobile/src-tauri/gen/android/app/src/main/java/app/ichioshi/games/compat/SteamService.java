package app.ichioshi.games.compat;

/** GameNative's Steam service (none here: GOG's games need no client). */
public final class SteamService {
    public static void onGameProcessesSuspended() {}
    public static void onGameProcessesResumed() {}
    public static void setKeepAlive(boolean keep) {}
    private SteamService() {}
}
