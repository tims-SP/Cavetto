package app.cavetto.devhost;

import dev.rune.RuneActivity;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

public class CavettoDevActivity extends RuneActivity {
    private static final long MAX_IMPORT_BYTES = 64L * 1024L * 1024L;

    static {
        try {
            System.loadLibrary("c++_shared");
        } catch (UnsatisfiedLinkError ignored) {
        }
    }

    private void writeConfigFile(String name, String value) {
        if (value == null || value.isEmpty()) {
            return;
        }
        try {
            File dir = getFilesDir();
            if (!dir.exists()) {
                dir.mkdirs();
            }
            try (FileOutputStream fos = new FileOutputStream(new File(dir, name))) {
                fos.write(value.getBytes(StandardCharsets.UTF_8));
            }
        } catch (Exception ignored) {
        }
    }

    private String safeName(String raw) {
        if (raw == null) return null;
        int slash = Math.max(raw.lastIndexOf('/'), raw.lastIndexOf('\\'));
        String name = slash >= 0 ? raw.substring(slash + 1) : raw;
        String lower = name.toLowerCase(java.util.Locale.ROOT);
        boolean supported = lower.endsWith(".cavetto") || lower.endsWith(".pub");
        if (!supported) return null;
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < name.length(); i++) {
            char c = name.charAt(i);
            if (c < 32 || c == 127 || c == '/' || c == '\\' || c == ':' || c == '*' || c == '?' || c == '"' || c == '<' || c == '>' || c == '|') {
                continue;
            }
            out.append(c);
        }
        String cleaned = out.toString().trim();
        if (cleaned.isEmpty() || cleaned.startsWith(".")) return null;
        int dot = cleaned.lastIndexOf('.');
        String stem = cleaned.substring(0, dot);
        if (stem.isEmpty()) return null;
        if (stem.length() > 96) stem = stem.substring(0, 96);
        String suffix = cleaned.substring(dot).toLowerCase(java.util.Locale.ROOT);
        return stem + suffix;
    }

    private String displayName(Uri uri) {
        String name = null;
        try (Cursor cursor = getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (index >= 0) name = cursor.getString(index);
            }
        } catch (Exception ignored) {
        }
        if (name == null) name = uri.getLastPathSegment();
        if (name == null) return null;
        try {
            name = java.net.URLDecoder.decode(name, "UTF-8");
        } catch (Exception ignored) {
        }
        return safeName(name);
    }

    private void copyEntry(Uri uri) {
        String name = displayName(uri);
        if (name == null) return;
        File dir = new File(getFilesDir(), "imports");
        if (!dir.exists() && !dir.mkdirs()) return;
        File target = new File(dir, name);
        File temp = new File(dir, "." + name + ".part");
        try (InputStream input = getContentResolver().openInputStream(uri);
             FileOutputStream output = new FileOutputStream(temp)) {
            if (input == null) return;
            byte[] buffer = new byte[64 * 1024];
            long total = 0;
            int read;
            while ((read = input.read(buffer)) >= 0) {
                total += read;
                if (total > MAX_IMPORT_BYTES) {
                    temp.delete();
                    return;
                }
                output.write(buffer, 0, read);
            }
            output.getFD().sync();
            if (target.exists()) target.delete();
            if (!temp.renameTo(target)) temp.delete();
        } catch (Exception ignored) {
            temp.delete();
        }
    }

    @SuppressWarnings("deprecation")
    private void importIncoming(Intent intent) {
        if (intent == null) return;
        String action = intent.getAction();
        List<Uri> uris = new ArrayList<>();
        if (Intent.ACTION_SEND.equals(action)) {
            Uri stream = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (stream != null) uris.add(stream);
            else if (intent.getData() != null) uris.add(intent.getData());
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(action)) {
            ArrayList<Uri> streams = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (streams != null) uris.addAll(streams);
        } else if (Intent.ACTION_VIEW.equals(action)) {
            if (intent.getData() != null) uris.add(intent.getData());
        }
        for (Uri uri : uris) {
            if (uri != null) copyEntry(uri);
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        Intent intent = getIntent();
        if (intent != null) {
            writeConfigFile("framework.txt", intent.getStringExtra("framework"));
            writeConfigFile("tls.txt", intent.getStringExtra("tls"));
            importIncoming(intent);
        }
        super.onCreate(savedInstanceState);
        Camera2Session.attach(this);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        setIntent(intent);
        importIncoming(intent);
        super.onNewIntent(intent);
    }
}
