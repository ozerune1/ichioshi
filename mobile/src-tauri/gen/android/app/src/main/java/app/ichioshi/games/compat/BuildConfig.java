package app.ichioshi.games.compat;

/** What GameNative's runtime asks of its app's build: Ichioshi's answers. */
public final class BuildConfig {
    /** Android 10 and later: guest binaries run through the system's linker. */
    public static final boolean MODERN_ANDROID = true;
    public static final boolean DEBUG = false;
    public static final boolean XR_BUILD = false;
    /** The preload that redirects the guest's paths (in the image). */
    public static final String PRELOAD_BIONIC_SO = "libredirect-bionic.so";
    private BuildConfig() {}
}
