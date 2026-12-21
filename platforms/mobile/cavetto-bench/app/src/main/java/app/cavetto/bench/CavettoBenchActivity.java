package app.cavetto.bench;

import dev.rune.RuneActivity;

public final class CavettoBenchActivity extends RuneActivity {
    static {
        System.loadLibrary("c++_shared");
    }
}
