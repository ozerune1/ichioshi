package app.ichioshi.games.compat;

/** How far a runtime part's download is (0 to 1). */
public interface ProgressCallback {
    void onProgress(float progress);
}
