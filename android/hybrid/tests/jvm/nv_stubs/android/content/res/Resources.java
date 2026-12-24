package android.content.res;

import android.util.DisplayMetrics;

public class Resources {
    private static final Resources SYSTEM = new Resources();
    private static final int LINK = 15;
    public String linkLabel;
    public static Resources getSystem() { return SYSTEM; }
    public int getIdentifier(String name, String type, String pkg) {
        return "granularity_label_link".equals(name) && "string".equals(type) && "android".equals(pkg) ? LINK : 0;
    }
    public CharSequence getText(int id, CharSequence fallback) {
        return id == LINK && linkLabel != null ? linkLabel : fallback;
    }

    private final DisplayMetrics metrics = new DisplayMetrics();
    public DisplayMetrics getDisplayMetrics() { return metrics; }
}
