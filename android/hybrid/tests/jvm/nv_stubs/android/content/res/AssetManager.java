package android.content.res;

import java.io.IOException;

public final class AssetManager {
    public AssetFileDescriptor openFd(String path) throws IOException {
        throw new AssertionError("No test plays a packaged asset: " + path);
    }
}
