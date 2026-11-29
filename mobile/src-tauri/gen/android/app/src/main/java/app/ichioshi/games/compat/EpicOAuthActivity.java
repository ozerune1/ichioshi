package app.ichioshi.games.compat;

import android.app.Activity;

/** GameNative's Epic sign-in (Epic's games aren't run here). */
public class EpicOAuthActivity extends Activity {
    public static final String EXTRA_GAME_AUTH_URL = "gameAuthUrl";
}
