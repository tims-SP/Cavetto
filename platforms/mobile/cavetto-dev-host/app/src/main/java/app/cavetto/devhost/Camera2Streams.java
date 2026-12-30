package app.cavetto.devhost;

import android.graphics.Matrix;
import android.util.Size;

/** Advertised, bounded outputs for a single back camera. */
final class Camera2Streams {
    final Size photo;
    final Size frame;

    private Camera2Streams(Size photo, Size frame) {
        this.photo = photo;
        this.frame = frame;
    }

    private static int area(Size size) {
        if (size == null) return 0;
        int w = size.getWidth(), h = size.getHeight();
        return w > 0 && h > 0 && w <= 1920 && h <= 1080 ? w * h : 0;
    }

    // Maximize JPEG area first, then preview area, over matching pairs only.
    static Camera2Streams choose(Size[] photos, Size[] frames) {
        if (photos == null || frames == null) return null;
        Camera2Streams best = null;
        int bestPhoto = 0, bestFrame = 0;
        for (Size photo : photos) {
            int pixels = area(photo);
            if (pixels == 0 || pixels < bestPhoto) continue;
            for (Size frame : frames) {
                int preview = area(frame);
                if (preview == 0 || (pixels == bestPhoto && preview <= bestFrame)) continue;
                if (photo.getWidth() * frame.getHeight() != photo.getHeight() * frame.getWidth()) continue;
                best = new Camera2Streams(photo, frame);
                bestPhoto = pixels;
                bestFrame = preview;
            }
        }
        return best;
    }

    static int jpegOrientation(int sensor, int rotation) {
        return (sensor + 360 - rotation * 90) % 360;
    }

    // TextureView already applies sensor rotation. Undo display rotation, then
    // center-crop using the actual orientation of the back-camera image.
    Matrix transform(int sensor, int rotation, float w, float h) {
        boolean rotated = jpegOrientation(sensor, rotation) % 180 != 0;
        float width = rotated ? frame.getHeight() : frame.getWidth();
        float height = rotated ? frame.getWidth() : frame.getHeight();
        float scale = Math.max(w / width, h / height);
        Matrix matrix = new Matrix();
        matrix.setRotate(-90 * rotation, w / 2, h / 2);
        boolean swap = rotation % 2 != 0;
        matrix.postScale(width * scale / (swap ? h : w), height * scale / (swap ? w : h),
                w / 2, h / 2);
        return matrix;
    }
}
