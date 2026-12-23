package android.graphics;

public final class RenderEffect {
    public static RenderEffect createBlurEffect(float x, float y, Shader.TileMode edge) {
        return new RenderEffect();
    }

    public static RenderEffect createShaderEffect(Shader shader) {
        return new RenderEffect();
    }

    public static RenderEffect createBlendModeEffect(RenderEffect under, RenderEffect over, BlendMode mode) {
        return new RenderEffect();
    }
}
