package app.cavetto.devhost;

import dev.rune.RuneActivity;
import android.content.Intent;
import android.os.Bundle;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;

public class CavettoDevActivity extends RuneActivity {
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

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        Intent intent = getIntent();
        if (intent != null) {
            writeConfigFile("framework.txt", intent.getStringExtra("framework"));
            writeConfigFile("tls.txt", intent.getStringExtra("tls"));
        }
        super.onCreate(savedInstanceState);
        Camera2Session.attach(this);
        DocumentPickerSession.attach(this);
    }
}
