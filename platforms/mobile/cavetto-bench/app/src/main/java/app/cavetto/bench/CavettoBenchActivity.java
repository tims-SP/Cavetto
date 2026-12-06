package app.cavetto.bench;

import android.app.NativeActivity;

public class CavettoBenchActivity extends NativeActivity {
    static {
        try {
            System.loadLibrary("c++_shared");
        } catch (UnsatisfiedLinkError ignored) {
        }
    }
}
