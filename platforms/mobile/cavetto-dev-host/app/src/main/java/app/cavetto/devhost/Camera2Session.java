package app.cavetto.devhost;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.Dialog;
import android.app.DialogFragment;
import android.content.DialogInterface;
import android.content.pm.PackageManager;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureFailure;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.OutputConfiguration;
import android.hardware.camera2.params.SessionConfiguration;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Display;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.widget.Button;
import android.widget.Toast;
import java.lang.ref.WeakReference;
import java.nio.ByteBuffer;
import java.util.Arrays;

/**
 * One foreground Camera2 request. Only the native Images host can present it.
 * The opaque request belongs to its installation and generation. Never persist
 * it in a Bundle or automatically resume camera access after recreation.
 */
@SuppressWarnings("deprecation") // RuneActivity is a platform Activity, without AndroidX.
public final class Camera2Session extends DialogFragment {
    private static final int PERMISSION = 1;
    // JNI completion codes. Only a successful Core publication reports SAVED.
    private static final int CANCELLED = 0, DENIED = 1, SAVED = 2, FAILED = 3;
    private static final int MAX_BYTES = 8 * 1024 * 1024;
    private static final String TAG = "cavetto.camera2";
    private static final Handler UI = new Handler(Looper.getMainLooper());
    private static volatile WeakReference<Activity> owner = new WeakReference<>(null);
    private static Camera2Session pending;

    private static native void registerHost();
    private static native boolean confirm(long request);
    private static native boolean active(long request);
    private static native boolean beginSave(long request);
    private static native boolean save(long request, byte[] jpeg);
    private static native void finish(long request, int outcome);

    static void attach(Activity activity) {
        if (pending != null) pending.stop(null, false);
        owner = new WeakReference<>(activity);
        registerHost();
    }

    // The native provider calls this on a worker. No prompt, open or camera
    // stream is involved. An Android grant is only a current observation.
    private static int observe() {
        Activity activity = owner.get();
        if (activity == null || activity.isDestroyed() || activity.isFinishing()) return 0;
        PackageManager pm = activity.getPackageManager();
        try {
            String[] requested = pm.getPackageInfo(activity.getPackageName(),
                    PackageManager.GET_PERMISSIONS).requestedPermissions;
            if (requested == null || !Arrays.asList(requested).contains(Manifest.permission.CAMERA)) return 1;
            if (!pm.hasSystemFeature(PackageManager.FEATURE_CAMERA)) return 2;
            return activity.checkSelfPermission(Manifest.permission.CAMERA)
                    == PackageManager.PERMISSION_GRANTED ? 4 : 3;
        } catch (PackageManager.NameNotFoundException | RuntimeException error) {
            return 0;
        }
    }

    // Called from the host worker. Return before any user interaction or I/O.
    private static boolean present(long request, boolean prompt) {
        return UI.post(() -> {
            Activity activity = owner.get();
            if (pending != null || activity == null || activity.isFinishing()
                    || activity.isDestroyed() || !activity.hasWindowFocus()
                    || activity.getFragmentManager().isStateSaved()) {
                finish(request, CANCELLED);
                return;
            }
            Camera2Session session = new Camera2Session();
            session.ticket = request;
            session.prompt = prompt;
            pending = session;
            session.show(activity.getFragmentManager(), TAG);
            UI.postDelayed(session.timeout, 120_000);
        });
    }

    // Only the Gateway's approved provider can continue from the native
    // confirmation to the OS permission check. An unsolicited call has no UI.
    private static boolean activate(long request) {
        return UI.post(() -> {
            if (pending != null && pending.ticket == request) pending.requestCamera();
        });
    }

    private static void cancel(long request) {
        UI.post(() -> {
            if (pending != null && pending.ticket == request) pending.stop(null, false);
        });
    }

    private long ticket;
    private boolean prompt, confirmed, approved, asking, opening, taking;
    private CameraDevice camera;
    private CameraCaptureSession capture;
    private ImageReader reader;
    private TextureView preview;
    private Surface surface;
    private Camera2Streams streams;
    private int sensorOrientation, rotation = -1;
    private Button button;
    private final Runnable timeout = () -> stop("Camera timed out", false);

    @Override
    public Dialog onCreateDialog(Bundle state) {
        Activity activity = getActivity();
        preview = new TextureView(activity);
        preview.setVisibility(View.GONE);
        preview.setMinimumHeight((int) (240 * getResources().getDisplayMetrics().density));
        preview.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override public void onSurfaceTextureAvailable(SurfaceTexture texture, int w, int h) {
                if (opening) open();
            }
            @Override public void onSurfaceTextureSizeChanged(SurfaceTexture texture, int w, int h) {
                if (surface != null) updatePreview(true);
            }
            @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture texture) {
                if (surface != null) stop(null, false);
                return true;
            }
            @Override public void onSurfaceTextureUpdated(SurfaceTexture texture) {
                // A 180-degree display rotation need not change the texture size.
                if (capture == null || taking || !updatePreview(false)) return;
                if (!button.isEnabled() && ready()) button.setEnabled(true);
            }
        });
        return new AlertDialog.Builder(activity)
                .setTitle("Images · Camera")
                .setMessage((prompt ? "Allow Images to use your camera for this session? " : "")
                        + "Take one photo and save it in Cavetto Home → Imports, visible in Files.")
                .setView(preview)
                .setPositiveButton(prompt ? "Allow & open" : "Open camera", null)
                .setNegativeButton("Cancel", null)
                .create();
    }

    @Override public void onResume() {
        super.onResume();
        if (!live()) {
            stop(null, false);
            return;
        }
        button = ((AlertDialog) getDialog()).getButton(DialogInterface.BUTTON_POSITIVE);
        button.setOnClickListener(view -> {
            if (!live() || !getDialog().getWindow().getDecorView().hasWindowFocus()) return;
            button.setEnabled(false);
            if (capture != null) {
                shoot();
            } else if (!confirmed) {
                confirmed = confirm(ticket);
                if (!confirmed) stop("Camera request expired", false);
            }
        });
        if (opening) open();
    }

    private void requestCamera() {
        if (!confirmed || approved) return;
        approved = true;
        if (!live() || !isResumed() || !getDialog().getWindow().getDecorView().hasWindowFocus()) {
            stop(null, false);
        } else if (permitted()) {
            open();
        } else {
            asking = true;
            try {
                requestPermissions(new String[]{Manifest.permission.CAMERA}, PERMISSION);
            } catch (RuntimeException error) {
                failed(error);
            }
        }
    }

    @Override public void onRequestPermissionsResult(int code, String[] names, int[] results) {
        if (code != PERMISSION || !asking || !live()) return;
        asking = false;
        if (results.length == 0) {
            stop(null, false);
        } else if (results[0] != PackageManager.PERMISSION_GRANTED || !permitted()) {
            stop("Android camera permission was denied", true);
        } else {
            open();
        }
    }

    private boolean live() {
        return pending == this && ticket != 0 && getActivity() == owner.get()
                && getActivity() != null && !getActivity().isFinishing() && (!approved || active(ticket));
    }

    private boolean permitted() {
        return getActivity().checkSelfPermission(Manifest.permission.CAMERA)
                == PackageManager.PERMISSION_GRANTED;
    }

    private boolean ready() {
        if (!approved || !live() || !isResumed()) {
            stop(null, false);
            return false;
        }
        if (!permitted()) {
            stop("Android camera permission was withdrawn", true);
            return false;
        }
        return true;
    }

    @SuppressLint("MissingPermission") // ready() checks CAMERA immediately before openCamera.
    private void open() {
        if (preview != null) preview.setVisibility(View.VISIBLE);
        if (!isResumed() || preview == null || !preview.isAvailable()) {
            opening = true;
            return;
        }
        opening = false;
        if (!ready()) return;
        try {
            CameraManager manager = getActivity().getSystemService(CameraManager.class);
            for (String id : manager.getCameraIdList()) {
                CameraCharacteristics info = manager.getCameraCharacteristics(id);
                if (!Integer.valueOf(CameraCharacteristics.LENS_FACING_BACK)
                        .equals(info.get(CameraCharacteristics.LENS_FACING))) continue;
                StreamConfigurationMap map = info.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
                if (map == null) continue;
                Integer sensor = info.get(CameraCharacteristics.SENSOR_ORIENTATION);
                if (sensor == null) continue;
                streams = Camera2Streams.choose(map.getOutputSizes(ImageFormat.JPEG),
                        map.getOutputSizes(SurfaceTexture.class));
                if (streams == null) continue;
                sensorOrientation = sensor;
                SurfaceTexture texture = preview.getSurfaceTexture();
                texture.setDefaultBufferSize(streams.frame.getWidth(), streams.frame.getHeight());
                surface = new Surface(texture);
                if (!updatePreview(true)) return;
                reader = ImageReader.newInstance(streams.photo.getWidth(), streams.photo.getHeight(),
                        ImageFormat.JPEG, 1);
                reader.setOnImageAvailableListener(this::received, UI);
                button.setText("Take photo & save");
                manager.openCamera(id, deviceEvents, UI);
                return;
            }
            stop("No compatible back camera", false);
        } catch (CameraAccessException | RuntimeException error) {
            failed(error);
        }
    }

    private boolean updatePreview(boolean resized) {
        try {
            Display display = preview.getDisplay();
            if (display == null || preview.getWidth() <= 0 || preview.getHeight() <= 0) {
                stop(null, false);
                return false;
            }
            int current = display.getRotation();
            if (resized || current != rotation) {
                preview.setTransform(streams.transform(sensorOrientation, current,
                        preview.getWidth(), preview.getHeight()));
                rotation = current;
            }
            return true;
        } catch (RuntimeException error) {
            failed(error);
            return false;
        }
    }

    private final CameraDevice.StateCallback deviceEvents = new CameraDevice.StateCallback() {
        @Override public void onOpened(CameraDevice device) {
            if (!ready()) {
                close(device);
                return;
            }
            camera = device;
            try {
                device.createCaptureSession(new SessionConfiguration(SessionConfiguration.SESSION_REGULAR,
                        Arrays.asList(new OutputConfiguration(surface), new OutputConfiguration(reader.getSurface())),
                        getActivity().getMainExecutor(), sessionEvents));
            } catch (CameraAccessException | RuntimeException error) {
                failed(error);
            }
        }
        @Override public void onDisconnected(CameraDevice device) {
            if (device != camera) close(device);
            stop("Camera disconnected", false);
        }
        @Override public void onError(CameraDevice device, int error) {
            if (device != camera) close(device);
            stop("Camera unavailable", false);
        }
    };

    private final CameraCaptureSession.StateCallback sessionEvents = new CameraCaptureSession.StateCallback() {
        @Override public void onConfigured(CameraCaptureSession session) {
            if (!ready()) {
                close(session);
                return;
            }
            capture = session;
            try {
                CaptureRequest.Builder view = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                view.addTarget(surface);
                session.setRepeatingRequest(view.build(), null, UI);
            } catch (CameraAccessException | RuntimeException error) {
                failed(error);
            }
        }
        @Override public void onConfigureFailed(CameraCaptureSession session) {
            stop("Camera preview unavailable", false);
        }
    };

    private void shoot() {
        if (taking || !ready() || !updatePreview(false)) return;
        taking = true;
        UI.removeCallbacks(timeout);
        UI.postDelayed(timeout, 15_000);
        try {
            CaptureRequest.Builder shot = camera.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
            shot.addTarget(reader.getSurface());
            shot.set(CaptureRequest.JPEG_ORIENTATION,
                    Camera2Streams.jpegOrientation(sensorOrientation, rotation));
            capture.capture(shot.build(), new CameraCaptureSession.CaptureCallback() {
                @Override public void onCaptureFailed(CameraCaptureSession session,
                        CaptureRequest request, CaptureFailure failure) {
                    if (session == capture) stop("Photo capture failed", false);
                }
                @Override public void onCaptureSequenceAborted(CameraCaptureSession session, int sequenceId) {
                    if (session == capture) stop("Photo capture aborted", false);
                }
            }, UI);
        } catch (CameraAccessException | RuntimeException error) {
            failed(error);
        }
    }

    private void received(ImageReader source) {
        if (source != reader || !taking || !ready()) return;
        byte[] jpeg;
        try (Image image = source.acquireNextImage()) {
            if (image == null) return;
            ByteBuffer data = image.getPlanes()[0].getBuffer();
            if (data.remaining() < 4 || data.remaining() > MAX_BYTES) {
                stop("Photo size unsupported", false);
                return;
            }
            jpeg = new byte[data.remaining()];
            data.get(jpeg);
        } catch (RuntimeException error) {
            failed(error);
            return;
        }
        // The shutter commits this photo. Close the camera before I/O. Once
        // saving, dismissing the dialog must not report a spurious cancellation.
        long id = ticket;
        // Files can become active before the worker gets its first turn.
        if (!beginSave(id)) {
            stop(null, false);
            return;
        }
        detach();
        dismissAllowingStateLoss();
        new Thread(() -> {
            boolean saved = false;
            try {
                saved = save(id, jpeg);
            } catch (RuntimeException error) {
                android.util.Log.w(TAG, "Camera save failed");
            }
            finish(id, saved ? SAVED : FAILED);
        }, "cavetto-photo-save").start();
    }

    private void failed(Exception error) {
        stop("Camera unavailable", error instanceof SecurityException);
    }

    // A failing driver must not leave another output open or lose the completion.
    static void close(AutoCloseable... resources) {
        for (AutoCloseable resource : resources) {
            if (resource == null) continue;
            try {
                resource.close();
            } catch (Exception error) {
                android.util.Log.w(TAG, "Camera resource close failed");
            }
        }
    }

    private void detach() {
        pending = null;
        ticket = 0;
        UI.removeCallbacks(timeout);
        CameraCaptureSession session = capture;
        capture = null;
        close(session, camera, reader, surface == null ? null : surface::release);
        camera = null;
        reader = null;
        surface = null;
    }

    private void stop(String message, boolean denied) {
        if (pending == this) {
            long id = ticket;
            detach();
            finish(id, denied ? DENIED : message == null ? CANCELLED : FAILED);
            if (message != null && getActivity() != null) {
                Toast.makeText(getActivity(), message, Toast.LENGTH_SHORT).show();
            }
        }
        dismissAllowingStateLoss();
    }

    @Override public void onPause() {
        if (!asking) stop(null, false);
        super.onPause();
    }

    @Override public void onStop() {
        stop(null, false);
        super.onStop();
    }

    @Override public void onDismiss(DialogInterface dialog) {
        stop(null, false);
        super.onDismiss(dialog);
    }
}
