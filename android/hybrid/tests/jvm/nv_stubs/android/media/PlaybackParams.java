package android.media;

public class PlaybackParams {
    private float speed = 1f;

    public float getSpeed() { return speed; }
    public PlaybackParams setSpeed(float value) {
        speed = value;
        return this;
    }
}
