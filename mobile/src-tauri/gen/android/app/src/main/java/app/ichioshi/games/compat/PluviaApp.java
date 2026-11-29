package app.ichioshi.games.compat;

import android.view.Display;

/** GameNative's app object, as its runtime uses it: the screen's size. */
public final class PluviaApp {
    public static final Events events = new Events();
    /** The screen's size ("1280x720"), set by the game's activity. */
    public static volatile String screenSize = "1280x720";

    public static String getNativeDisplaySize() { return screenSize; }
    public static String getDefaultScreenSize() { return screenSize; }
    public static Display.HdrCapabilities getDisplayHdrCapabilities() { return null; }

    public static final class Events {
        public void emitJava(Object event) {}
    }
    private PluviaApp() {}
}
