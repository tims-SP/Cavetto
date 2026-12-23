package app.cavetto.devhost;

import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.graphics.RectF;
import android.graphics.SurfaceTexture;
import android.media.ImageReader;
import android.os.Looper;
import android.util.Size;
import android.view.Surface;

/** Android framework checks only. No Activity, permission prompt, camera access or JNI. */
public final class Camera2SessionTest {
    private static void check(boolean ok, String message) {
        if (!ok) throw new AssertionError(message);
    }

    private static void near(float actual, float expected) {
        check(Math.abs(actual - expected) < 0.01f, actual + " != " + expected);
    }

    private static Camera2Streams sizes() {
        Size wide = new Size(1920, 1080), photo = new Size(1440, 1080);
        Size frame = new Size(640, 480), small = new Size(320, 240);
        Size hd = new Size(1280, 720), huge = new Size(2560, 1440);
        Size[] photos = {wide, photo};
        Camera2Streams pair = Camera2Streams.choose(photos, new Size[]{frame});
        check(pair != null && pair.photo.equals(photo) && pair.frame.equals(frame),
                "a larger unmatched JPEG masked the 4:3 pair");
        for (Size[] order : new Size[][]{photos, {photo, wide}}) {
            Camera2Streams best = Camera2Streams.choose(order, new Size[]{frame, huge, hd, small});
            check(best.photo.equals(wide) && best.frame.equals(hd), "prefer largest compatible JPEG");
            best = Camera2Streams.choose(order, new Size[]{frame, new Size(320, 180)});
            check(best.photo.equals(wide), "JPEG takes priority over preview area");
            best = Camera2Streams.choose(order, new Size[]{small, frame, small});
            check(best.frame.equals(frame), "prefer largest compatible preview");
        }
        check(Camera2Streams.choose(null, photos) == null, "missing photo list");
        check(Camera2Streams.choose(photos, null) == null, "missing frame list");
        check(Camera2Streams.choose(photos, new Size[0]) == null, "empty frame list");
        check(Camera2Streams.choose(new Size[]{wide}, new Size[]{frame}) == null, "aspect mismatch");
        check(Camera2Streams.choose(new Size[]{huge}, new Size[]{hd}) == null, "JPEG cap");
        check(Camera2Streams.choose(photos, new Size[]{huge, new Size(0, 0)}) == null, "preview cap");
        return pair;
    }

    private static void rotation(Camera2Streams pair) {
        int[][] expected = {{0, 270, 180, 90}, {90, 0, 270, 180},
                            {180, 90, 0, 270}, {270, 180, 90, 0}};
        for (int sensor = 0; sensor < 360; sensor += 90) {
            for (int turn = Surface.ROTATION_0; turn <= Surface.ROTATION_270; turn++) {
                int degrees = expected[sensor / 90][turn];
                check(Camera2Streams.jpegOrientation(sensor, turn) == degrees, "JPEG rotation");
                for (float w : new float[]{360, 640}) {
                    float h = 1000 - w;
                    Matrix transform = pair.transform(sensor, turn, w, h);
                    RectF bounds = new RectF(0, 0, w, h);
                    transform.mapRect(bounds);
                    near(bounds.centerX(), w / 2);
                    near(bounds.centerY(), h / 2);
                    near(bounds.width() / bounds.height(), degrees % 180 == 0 ? 4f / 3 : 3f / 4);
                    near(Math.min(bounds.width() / w, bounds.height() / h), 1);
                    // Opposite rotations have identical dimensions but opposite image directions.
                    float[] axis = {1, 0};
                    transform.mapVectors(axis);
                    check(new float[]{axis[0], -axis[1], -axis[0], axis[1]}[turn] > 0,
                            "wrong display rotation");
                }
            }
        }
    }

    @SuppressWarnings("deprecation")
    public static void main(String[] args) {
        if (Looper.getMainLooper() == null) Looper.prepareMainLooper();
        Camera2Streams pair = sizes();
        System.out.println("PASS streams, fallback " + pair.photo + " + " + pair.frame);
        rotation(pair);
        System.out.println("PASS 16 JPEG orientations and 32 preview transforms");
        SurfaceTexture texture = new SurfaceTexture(false);
        Surface preview = new Surface(texture);
        try (ImageReader reader = ImageReader.newInstance(640, 480, ImageFormat.JPEG, 1)) {
            Surface jpeg = reader.getSurface();
            check(jpeg.isValid() && preview.isValid(), "outputs not initialized");
            Camera2Session.close(() -> { throw new IllegalStateException(); },
                    null, reader, preview::release);
            check(!jpeg.isValid() && !preview.isValid(), "close failure leaked later outputs");
            System.out.println("PASS JPEG and preview surfaces released after injected close failure");
        } finally {
            preview.release();
            texture.release();
        }
    }
}
