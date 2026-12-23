package android.media;

import android.content.Context;
import android.net.Uri;
import android.view.Surface;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/** Records the calls that change playback. A test decides what {@link #isPlaying} answers. */
public class MediaPlayer {
    public static final int SEEK_CLOSEST = 3;

    public interface OnPreparedListener { void onPrepared(MediaPlayer mp); }
    public interface OnCompletionListener { void onCompletion(MediaPlayer mp); }
    public interface OnErrorListener { boolean onError(MediaPlayer mp, int what, int extra); }
    public interface OnVideoSizeChangedListener { void onVideoSizeChanged(MediaPlayer mp, int width, int height); }

    public static MediaPlayer latest;

    public final List<String> calls = new ArrayList<>();
    public boolean playing;
    public int position;
    /** The address, or the text read from the file. */
    public String source;
    public boolean released;
    private boolean looping;
    private PlaybackParams params = new PlaybackParams();
    private OnPreparedListener prepared;
    private OnCompletionListener completion;

    public MediaPlayer() { latest = this; }

    public void prepare() { prepared.onPrepared(this); }
    public void complete() {
        position = getDuration();
        completion.onCompletion(this);
    }
    /** The calls since the last one, joined with spaces. */
    public String take() {
        String taken = String.join(" ", calls);
        calls.clear();
        return taken;
    }

    public void setAudioAttributes(AudioAttributes attributes) {}
    public void setDataSource(FileDescriptor file, long offset, long length) {}
    public void setDataSource(FileDescriptor file) throws IOException {
        source = new String(new FileInputStream(file).readAllBytes());
    }
    public void setDataSource(Context context, Uri uri) { source = uri.toString(); }
    public void setSurface(Surface surface) {}
    public void setOnPreparedListener(OnPreparedListener l) { prepared = l; }
    public void setOnCompletionListener(OnCompletionListener l) { completion = l; }
    public void setOnErrorListener(OnErrorListener l) {}
    public void setOnVideoSizeChangedListener(OnVideoSizeChangedListener l) {}
    public void prepareAsync() {}
    public void release() { released = true; }
    public int getVideoWidth() { return 0; }
    public int getVideoHeight() { return 0; }
    public int getDuration() { return 60_000; }
    public int getCurrentPosition() { return position; }
    public boolean isPlaying() { return playing; }
    public boolean isLooping() { return looping; }
    public void setLooping(boolean value) { looping = value; }
    public void setVolume(float left, float right) { calls.add("volume " + left + "," + right); }
    public void seekTo(int ms) {
        position = ms;
        calls.add("seek " + ms);
    }
    public void seekTo(long ms, int mode) {
        position = (int) ms;
        calls.add("seek " + ms + (mode == SEEK_CLOSEST ? " closest" : " mode " + mode));
    }
    public void start() { calls.add("start"); }
    public void pause() { calls.add("pause"); }
    public PlaybackParams getPlaybackParams() { return params; }
    public void setPlaybackParams(PlaybackParams p) {
        params = p;
        calls.add("speed " + p.getSpeed());
    }
}
