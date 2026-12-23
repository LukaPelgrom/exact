package android.graphics;

public class Path {
    public enum Op { DIFFERENCE }

    public enum Direction {
        CW,
        CCW
    }

    boolean hasRoundRect = false;
    boolean hasDifference = false;
    float left;
    float top;
    float right;
    float bottom;
    final float[] radii = new float[8];

    public Path() {}

    public void rewind() {
        reset();
    }

    public void reset() {
        hasRoundRect = false;
        hasDifference = false;
    }

    public boolean op(Path path, Op op) {
        if (op != Op.DIFFERENCE || !hasRoundRect || !path.hasRoundRect) {
            throw new UnsupportedOperationException("Expected two rounded rectangles");
        }
        hasDifference = true;
        return true;
    }

    public void addRoundRect(RectF rect, float[] radii, Direction dir) {
        addRoundRect(rect.left, rect.top, rect.right, rect.bottom, radii, dir);
    }

    public void addRoundRect(float left, float top, float right, float bottom, float[] radii, Direction dir) {
        this.hasRoundRect = true;
        this.left = left;
        this.top = top;
        this.right = right;
        this.bottom = bottom;
        if (radii != null && radii.length >= 8) {
            System.arraycopy(radii, 0, this.radii, 0, 8);
        }
    }

    public void addRoundRect(RectF rect, float rx, float ry, Direction dir) {
        addRoundRect(rect.left, rect.top, rect.right, rect.bottom, rx, ry, dir);
    }

    public void addRoundRect(float left, float top, float right, float bottom, float rx, float ry, Direction dir) {
        this.hasRoundRect = true;
        this.left = left;
        this.top = top;
        this.right = right;
        this.bottom = bottom;
        for (int i = 0; i < 8; i += 2) {
            this.radii[i] = rx;
            this.radii[i + 1] = ry;
        }
    }
}
