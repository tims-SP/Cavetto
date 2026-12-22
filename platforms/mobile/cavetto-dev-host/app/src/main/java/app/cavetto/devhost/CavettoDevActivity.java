package app.cavetto.devhost;

import dev.rune.RuneActivity;
import dev.rune.RuneView;
import android.content.Intent;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;

public class CavettoDevActivity extends RuneActivity {
    // Accessed on Android's main thread. A configuration reattach can reuse
    // Rune's empty host, but only the current Activity can mount a retry.
    private static CavettoDevActivity currentActivity;
    private byte[] startupSavedState;
    private long startupTicket;
    private boolean resumed;

    private static native long pendingStartup();
    private static native int prepareStartup(long ticket);
    private static native boolean mountStartup(long ticket);
    private static native void cancelStartup(long ticket);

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
        currentActivity = this;
        startupSavedState = savedInstanceState == null
                ? null : savedInstanceState.getByteArray(KEY_SAVED_STATE);
        if (startupSavedState != null && startupSavedState.length > RuneView.MAX_SAVED_STATE_BYTES) {
            startupSavedState = null;
        }
        super.onCreate(savedInstanceState);
        Camera2Session.attach(this);
        DocumentPickerSession.attach(this);
    }

    @Override
    protected View createSplashView() {
        final long ticket = pendingStartup();
        if (ticket == 0) return super.createSplashView();
        startupTicket = ticket;
        final View runeView = getRuneView();

        LinearLayout panel = new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setGravity(Gravity.CENTER);
        panel.setPadding(32, 32, 32, 32);
        TextView status = new TextView(this);
        status.setText("After the previous workspace closes, check and reopen it.");
        Button retry = new Button(this);
        retry.setText("Check and retry");
        panel.addView(status);
        panel.addView(retry);

        retry.setOnClickListener(view -> {
            if (!resumed || !canResume(ticket, runeView)) return;
            retry.setEnabled(false);
            status.setText("Checking the workspace…");
            new Thread(() -> {
                int result = prepareStartup(ticket);
                runOnUiThread(() -> {
                    if (!ownsStartupView(ticket, runeView) || result == -2) return;
                    if (result >= 0 && pendingStartup() != ticket) return;
                    if (result == 0) {
                        status.setText("The previous workspace is still closing. Check again after it closes.");
                        retry.setEnabled(true);
                    } else if (result == 1) {
                        if (!resumed) {
                            status.setText("The workspace is ready to reopen.");
                            retry.setEnabled(true);
                            return;
                        }
                        if (startupSavedState != null) {
                            getRuneView().restoreSavedState(startupSavedState);
                        }
                        if (mountStartup(ticket)) {
                            startupTicket = 0;
                            startupSavedState = null;
                            getRuneView().postWake();
                            return;
                        }
                        status.setText("The workspace could not be opened. Exit and reopen Cavetto to try again.");
                    } else {
                        status.setText("The workspace could not be opened. Exit and reopen Cavetto to try again.");
                    }
                });
            }, "cavetto-startup-retry").start();
        });
        return panel;
    }

    private boolean canResume(long ticket, View runeView) {
        return ownsStartupView(ticket, runeView) && pendingStartup() == ticket;
    }

    private boolean ownsStartupView(long ticket, View runeView) {
        return currentActivity == this && !isFinishing() && !isDestroyed()
                && startupTicket == ticket && getRuneView() == runeView;
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
    }

    @Override
    protected void onPause() {
        resumed = false;
        super.onPause();
    }

    @Override
    protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        if (startupTicket != 0 && pendingStartup() == startupTicket && startupSavedState != null) {
            state.putByteArray(KEY_SAVED_STATE, startupSavedState);
        }
    }

    @Override
    protected void onDestroy() {
        if (currentActivity == this) {
            currentActivity = null;
            if (!isChangingConfigurations() && startupTicket != 0) {
                cancelStartup(startupTicket);
            }
        }
        super.onDestroy();
    }
}
