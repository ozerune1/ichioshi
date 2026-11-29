package app.ichioshi.games.compat;

/** GameNative's gamescope settings (gamescope isn't used here). */
public final class GamescopeSettings {
    public static final String EXTRA_GUEST_GL = "gamescopeGuestGl";
    public static final String EXTRA_RESHADE = "gamescopeReshade";
    public static final String GUEST_GL_DEFAULT = "zink";
    public static final String GUEST_GL_KOPPER = "kopper";
    public static int[] scanoutSize(Object container) { return new int[] {1280, 720}; }
    public static String scalerArg(Object container) { return ""; }
    public static String outputGeometryArg(Object container) { return ""; }
    private GamescopeSettings() {}
}
