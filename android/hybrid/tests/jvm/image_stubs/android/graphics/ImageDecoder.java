package android.graphics;

import android.content.res.AssetManager;
import android.util.Size;
import java.awt.Rectangle;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import javax.imageio.ImageIO;

// Keep the source dimensions separate from the requested thumbnail.
public class ImageDecoder {
    public record Source(File file, byte[] bytes) {}
    public record ImageInfo(Size getSize) {}
    private int width, height;

    public void setAllocator(int allocator) {}
    public void setMemorySizePolicy(int policy) {}
    public void setTargetSize(int width, int height) {
        this.width = width;
        this.height = height;
    }
    public interface OnHeaderDecodedListener {
        void onHeaderDecoded(ImageDecoder decoder, ImageInfo info, Source source);
    }

    public static Source createSource(AssetManager assets, String path) {
        return new Source(new File(assets.root(), path), null);
    }

    public static Source createSource(ByteBuffer buffer) {
        byte[] bytes = new byte[buffer.remaining()];
        buffer.get(bytes);
        return new Source(null, bytes);
    }

    public static Bitmap decodeBitmap(Source source, OnHeaderDecodedListener listener) throws IOException {
        Object input = source.file() != null ? source.file() : new ByteArrayInputStream(source.bytes());
        try (var stream = ImageIO.createImageInputStream(input)) {
            var readers = ImageIO.getImageReaders(stream);
            if (!readers.hasNext()) throw new IOException("invalid image");
            var reader = readers.next();
            try {
                reader.setInput(stream);
                var decoder = new ImageDecoder();
                var size = new Size(reader.getWidth(0), reader.getHeight(0));
                decoder.setTargetSize(size.getWidth(), size.getHeight());
                listener.onHeaderDecoded(decoder, new ImageInfo(size), source);
                var bitmap = Bitmap.createBitmap(decoder.width, decoder.height, Bitmap.Config.ARGB_8888);
                var params = reader.getDefaultReadParam();
                params.setSourceRegion(new Rectangle(1, 1));
                bitmap.setPixel(0, 0, reader.read(0, params).getRGB(0, 0));
                return bitmap;
            } finally {
                reader.dispose();
            }
        }
    }
}
