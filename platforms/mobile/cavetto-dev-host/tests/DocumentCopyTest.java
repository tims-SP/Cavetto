package app.cavetto.devhost;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicBoolean;

public final class DocumentCopyTest {
    private static void check(boolean value) { if (!value) throw new AssertionError(); }
    private static void fails(InputStream input, OutputStream output, java.util.function.BooleanSupplier cancelled) throws Exception {
        try { DocumentCopy.copy(input, output, cancelled); throw new AssertionError("copy should fail"); }
        catch (IOException expected) { }
    }
    private static InputStream bytes(long length) {
        return new InputStream() {
            long left = length;
            public int read() { if (left-- > 0) return 1; return -1; }
            public int read(byte[] data, int start, int count) {
                if (left == 0) return -1;
                int got = (int)Math.min(left, count); Arrays.fill(data, start, start + got, (byte)1); left -= got; return got;
            }
        };
    }
    public static void main(String[] args) throws Exception {
        byte[] text = "來源\uD83D\uDE00\n".repeat(5000).getBytes(StandardCharsets.UTF_8);
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        check(DocumentCopy.copy(new ByteArrayInputStream(text), output, () -> false) == text.length);
        check(Arrays.equals(text, output.toByteArray()));
        check(DocumentCopy.copy(bytes(DocumentCopy.LIMIT), OutputStream.nullOutputStream(), () -> false) == DocumentCopy.LIMIT);
        fails(bytes(DocumentCopy.LIMIT + 1), OutputStream.nullOutputStream(), () -> false);
        fails(null, OutputStream.nullOutputStream(), () -> false);
        fails(bytes(1), OutputStream.nullOutputStream(), () -> true);
        AtomicBoolean cancelled = new AtomicBoolean(); output.reset();
        InputStream late = new ByteArrayInputStream(text) {
            public synchronized int read(byte[] data, int offset, int count) {
                int result = super.read(data, offset, count); cancelled.set(true); return result;
            }
        };
        fails(late, output, cancelled::get); check(output.size() == 0);
        fails(new InputStream() { public int read() throws IOException { throw new IOException("provider failure"); } }, output, () -> false);
        System.out.println("PASS UTF8 chunks, exact cap, over cap, missing stream, pre/late cancellation and provider failure");
    }
}
