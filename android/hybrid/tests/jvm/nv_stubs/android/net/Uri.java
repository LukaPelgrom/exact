package android.net;

public class Uri {
    private final java.net.URI uri;

    private Uri(String value) { uri = java.net.URI.create(value); }
    public static Uri parse(String value) { return new Uri(value); }
    public String getScheme() { return uri.getScheme(); }
    public String getHost() { return uri.getHost(); }
    @Override public String toString() { return uri.toString(); }
}
