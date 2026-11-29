package app.ichioshi.games.compat;

import android.content.Context;
import java.io.File;

/** The container's files (a Wine prefix's patterns), as the runtime asks for them. */
public final class ContainerFilesDownloaderKt {
    public static File ensureContainerFileAvailableBlocking(Context context, String id, ProgressCallback progress) {
        return app.ichioshi.games.RuntimeParts.INSTANCE.containerFile(context, id, progress);
    }
    private ContainerFilesDownloaderKt() {}
}
