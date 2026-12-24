package android.graphics;

public class Paint {
    public static final int ANTI_ALIAS_FLAG = 1;
    public static final int FILTER_BITMAP_FLAG = 2;

    public static class FontMetricsInt {
        public int ascent;
        public int descent;
        public int leading;
    }

    public enum Cap { BUTT, ROUND, SQUARE }

    public void setStrokeCap(Cap cap) {}
    public void setStrokeWidth(float width) {}

    public enum Style {
        FILL,
        STROKE
    }

    private boolean antiAlias;
    private boolean underline;
    private boolean strike;
    private int color;
    private Style style = Style.FILL;
    private Xfermode xfermode;
    private Shader shader;

    public Paint() {}

    public Paint(int flags) {
        antiAlias = (flags & ANTI_ALIAS_FLAG) != 0;
    }

    public boolean isAntiAlias() {
        return antiAlias;
    }

    public void setAntiAlias(boolean value) {
        antiAlias = value;
    }

    public boolean isUnderlineText() {
        return underline;
    }

    public void setUnderlineText(boolean value) {
        underline = value;
    }

    public boolean isStrikeThruText() {
        return strike;
    }

    public void setStrikeThruText(boolean value) {
        strike = value;
    }

    public void setColor(int color) {
        this.color = color;
    }

    public int getColor() {
        return color;
    }

    public void setStyle(Style style) {
        this.style = style;
    }

    public Style getStyle() {
        return style;
    }

    public Xfermode setXfermode(Xfermode xfermode) {
        this.xfermode = xfermode;
        return xfermode;
    }

    public Xfermode getXfermode() {
        return xfermode;
    }

    public Shader setShader(Shader shader) {
        this.shader = shader;
        return shader;
    }

    public Shader getShader() {
        return shader;
    }
}
