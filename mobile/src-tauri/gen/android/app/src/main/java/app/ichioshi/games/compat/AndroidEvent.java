package app.ichioshi.games.compat;

/** GameNative's app events the runtime sends (Ichioshi shows its own). */
public final class AndroidEvent {
    public static final class SetBootingSplashText {
        public final String text;
        public SetBootingSplashText(String text) { this.text = text; }
    }
    private AndroidEvent() {}
}
