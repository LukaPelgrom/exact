package android.content;

import android.content.res.AssetManager;
import java.io.File;

public abstract class Context {
    public abstract File getCacheDir();
    public abstract File getFilesDir();
    public abstract Intent registerReceiver(BroadcastReceiver receiver, IntentFilter filter);
    public abstract void unregisterReceiver(BroadcastReceiver receiver);

    public AssetManager getAssets() {
        return new AssetManager(getCacheDir());
    }
}
