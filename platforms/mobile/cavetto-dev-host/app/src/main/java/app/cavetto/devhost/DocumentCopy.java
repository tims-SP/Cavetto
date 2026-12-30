package app.cavetto.devhost;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.function.BooleanSupplier;

/** Bounded SAF transfer only. It owns neither the selected URI nor output file. */
final class DocumentCopy {
    static final long LIMIT = 32L * 1024 * 1024;
    static long copy(InputStream input, OutputStream output, BooleanSupplier cancelled) throws IOException {
        if (input == null) throw new IOException("Document unavailable");
        byte[] buffer = new byte[16384]; long total = 0;
        for (;;) {
            if (cancelled.getAsBoolean()) throw new IOException("Document cancelled");
            int count = input.read(buffer);
            if (cancelled.getAsBoolean()) throw new IOException("Document cancelled");
            if (count == -1) return total;
            if (count == 0) continue;
            if ((total += count) > LIMIT) throw new IOException("Document exceeds limit");
            output.write(buffer, 0, count);
        }
    }
}
