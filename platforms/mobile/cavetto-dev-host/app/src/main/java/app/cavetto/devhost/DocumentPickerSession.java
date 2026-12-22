package app.cavetto.devhost;

import android.app.Activity;
import android.app.Fragment;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.lang.ref.WeakReference;
import java.nio.file.Files;

/** One foreground SAF consent. No app-supplied URI, path or persistent grant. */
@SuppressWarnings("deprecation")
public final class DocumentPickerSession extends Fragment {
    private static final Handler UI = new Handler(Looper.getMainLooper());
    private static WeakReference<Activity> owner = new WeakReference<>(null);
    private static DocumentPickerSession pending;
    private static native void registerHost(String cacheRoot);
    private static native boolean complete(long id, String path, boolean failed);
    private long ticket;
    private boolean resultReceived;
    private boolean handedOff;
    private volatile boolean closed;
    private File allocation, staged;
    private volatile InputStream reading;

    static void attach(Activity activity) {
        if (pending != null) pending.finishWithoutFile(false);
        owner = new WeakReference<>(activity);
        registerHost(activity.getCacheDir().getAbsolutePath());
    }
    private static boolean available() {
        Activity a = owner.get();
        return a != null && !a.isFinishing() && !a.isDestroyed();
    }
    private static boolean dispatch(long id, boolean open) {
        return UI.post(() -> {
            if (!open) { if (pending != null && pending.ticket == id) pending.cancel(); return; }
            Activity a = owner.get();
            if (!available() || pending != null || !a.hasWindowFocus() || a.getFragmentManager().isStateSaved()) {
                complete(id, null, true); return;
            }
            DocumentPickerSession request = new DocumentPickerSession();
            request.ticket = id; pending = request;
            try { a.getFragmentManager().beginTransaction().add(request, "cavetto.document").commitNow(); }
            catch (RuntimeException error) { request.fail(); }
        });
    }
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        if (state != null || pending != this || ticket == 0) { cancel(); return; }
        try {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("*/*")
                    .addCategory(Intent.CATEGORY_OPENABLE).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            startActivityForResult(intent, 1);
        } catch (RuntimeException error) { fail(); }
    }
    @Override public void onActivityResult(int request, int result, Intent data) {
        if (request != 1 || pending != this || closed || resultReceived) return;
        resultReceived = true;
        if (result == Activity.RESULT_CANCELED) { finishWithoutFile(false); return; }
        Uri uri = data == null ? null : data.getData();
        if (result != Activity.RESULT_OK || uri == null || !"content".equals(uri.getScheme())) { fail(); return; }
        Activity activity = getActivity();
        if (activity == null || activity != owner.get() || activity.isFinishing()) { fail(); return; }
        new Thread(() -> copy(activity, uri), "cavetto-saf-copy").start();
    }
    private void copy(Activity activity, Uri uri) {
        try {
            String name;
            try (Cursor cursor = activity.getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                if (cursor == null || !cursor.moveToFirst()) throw new IllegalArgumentException();
                name = cursor.getString(0);
            }
            if (name == null || name.isEmpty() || name.length() > 255 || name.startsWith(".") || name.contains("/") || name.contains("\\") || name.chars().anyMatch(Character::isISOControl)) throw new IllegalArgumentException();
            synchronized (this) {
                if (closed) return;
                File base = new File(activity.getCacheDir(), "cavetto-saf");
                if (!base.isDirectory() && !base.mkdir()) throw new IllegalStateException();
                allocation = Files.createTempDirectory(base.toPath(), "request-").toFile();
                staged = new File(allocation, name);
            }
            try (InputStream input = activity.getContentResolver().openInputStream(uri);
                 FileOutputStream output = new FileOutputStream(staged)) {
                reading = input;
                if (input == null || closed) throw new IllegalArgumentException();
                DocumentCopy.copy(input, output, () -> closed);
                output.getFD().sync();
            }
            synchronized (this) {
                if (!closed && complete(ticket, staged.getCanonicalPath(), false)) {
                    handedOff = true;
                    return;
                }
            }
            UI.post(this::cancel);
        } catch (Exception error) { UI.post(this::fail); }
        finally { reading = null; }
    }
    private void fail() { finishWithoutFile(true); }
    private synchronized void finishWithoutFile(boolean failed) {
        // An accepted copy belongs to the original request until Rust releases it.
        if (closed || handedOff) return;
        complete(ticket, null, failed);
        cancel();
    }
    private synchronized void cancel() {
        if (closed) return;
        closed = true;
        InputStream input = reading;
        if (input != null) try { input.close(); } catch (Exception ignored) { }
        if (pending == this) pending = null;
        // Only files allocated by this request are owned here; the SAF source is never touched.
        if (staged != null) staged.delete();
        if (allocation != null) allocation.delete();
        if (isAdded()) getFragmentManager().beginTransaction().remove(this).commitAllowingStateLoss();
    }
    @Override public void onDestroy() {
        finishWithoutFile(false);
        super.onDestroy();
    }
}
