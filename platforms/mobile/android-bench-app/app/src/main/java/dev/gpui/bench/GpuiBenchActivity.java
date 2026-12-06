package dev.gpui.bench;

import android.app.NativeActivity;

public class GpuiBenchActivity extends NativeActivity {
    static {
        try {
            System.loadLibrary("c++_shared");
        } catch (UnsatisfiedLinkError ignored) {
        }
    }
}
