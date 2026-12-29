import java.nio.file.Files;
import java.nio.file.Path;
import java.lang.reflect.InvocationTargetException;
import java.net.URLClassLoader;
import java.util.Comparator;
import java.util.Map;
import javax.tools.ToolProvider;

/**
 * Runs from the repo root with a JDK: java platforms/mobile/cavetto-dev-host/tests/DocumentPickerLifecycleTest.java
 * The fixture compiles the production Java callbacks with Android stubs.
 * It calls dispatch by reflection, replaces registerHost with a no-op, and
 * records complete calls in a Java ticket table. The JNI bridge and native
 * Session retirement are outside this fixture.
 * Pass --cross-instance to run only the Activity rebind. The fixture injects
 * multi-select into the old Fragment before onCreate. The replacement starts
 * with production single-select behavior.
 */
class DocumentPickerLifecycleTest {
    static final String ROOT = "platforms/mobile/cavetto-dev-host/app/src/main/java/app/cavetto/devhost/";

    public static void main(String[] args) throws Exception {
        Path temp = Files.createTempDirectory("cavetto-saf-test-");
        try {
            run(temp, args.length == 1 && args[0].equals("--cross-instance") ? "crossInstance" : "run");
        } finally {
            try (var paths = Files.walk(temp)) {
                for (Path path : paths.sorted(Comparator.reverseOrder()).toList()) Files.delete(path);
            }
        }
    }

    static void run(Path temp, String scenario) throws Exception {
        Path files = temp.resolve("source");
        Path classes = Files.createDirectory(temp.resolve("classes"));
        Path cache = Files.createDirectory(temp.resolve("cache"));
        var sources = new java.util.ArrayList<String>();
        for (var stub : ANDROID.entrySet()) save(files, stub.getKey(), stub.getValue(), sources);
        String picker = Files.readString(Path.of(ROOT, "DocumentPickerSession.java"));
        picker = bind(picker, "private static native void registerHost(String cacheRoot);",
                      "private static void registerHost(String cacheRoot) {}");
        picker = bind(picker, "private static native boolean complete(long id, String path, boolean failed);",
                      "private static boolean complete(long id, String path, boolean failed) { return PickerChecks.complete(id, path, failed); }");
        save(files, "app/cavetto/devhost/DocumentPickerSession.java", picker, sources);
        save(files, "app/cavetto/devhost/PickerChecks.java", CHECKS, sources);
        sources.add(ROOT + "DocumentCopy.java");
        sources.add(ROOT + "DocumentPickerResult.java");
        var compiler = ToolProvider.getSystemJavaCompiler();
        if (compiler == null) throw new AssertionError("JDK compiler unavailable");
        var options = new java.util.ArrayList<>(java.util.List.of("-source", "17", "-target", "17", "-Xlint:-options", "-d", classes.toString()));
        options.addAll(sources);
        if (compiler.run(null, null, null, options.toArray(String[]::new)) != 0)
            throw new AssertionError("Picker fixture did not compile");
        try (var loader = new URLClassLoader(new java.net.URL[]{classes.toUri().toURL()})) {
            try {
                loader.loadClass("app.cavetto.devhost.PickerChecks").getMethod(scenario, Path.class).invoke(null, cache);
            } catch (InvocationTargetException failure) {
                throw new AssertionError("Picker lifecycle", failure.getCause());
            }
        }
    }

    static String bind(String source, String declaration, String replacement) {
        if (!source.contains(declaration)) throw new AssertionError("Unexpected JNI boundary: " + declaration);
        return source.replace(declaration, replacement);
    }

    static void save(Path root, String file, String text, java.util.List<String> sources) throws Exception {
        Path path = root.resolve(file);
        Files.createDirectories(path.getParent());
        Files.writeString(path, text);
        sources.add(path.toString());
    }

    static final Map<String, String> ANDROID = Map.ofEntries(
        Map.entry("android/app/Activity.java", """
            package android.app;
            import java.io.File;
            public class Activity {
                public static final int RESULT_OK = -1, RESULT_CANCELED = 0;
                public Fragment picker;
                public java.util.function.Consumer<Fragment> beforePickerCreate = fragment -> {};
                private final File cache;
                public java.util.function.Predicate<android.net.Uri> canRead = uri -> false;
                public int checkUriPermission(android.net.Uri uri, int pid, int uid, int mode) {
                    if (pid != 1 || uid != 2 || mode != android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        throw new AssertionError("unexpected permission request");
                    return canRead.test(uri) ? 0 : -1;
                }
                public Activity(File cache) { this.cache = cache; }
                public boolean isFinishing() { return false; }
                public boolean isDestroyed() { return false; }
                public boolean hasWindowFocus() { return true; }
                public File getCacheDir() { return cache; }
                public FragmentManager getFragmentManager() { return new FragmentManager(this); }
                public android.content.ContentResolver getContentResolver() { return new android.content.ContentResolver(); }
            }
            """),
        Map.entry("android/app/Fragment.java", """
            package android.app;
            import android.content.Intent;
            import android.os.Bundle;
            public class Fragment {
                Activity activity;
                public int launches;
                public Intent launchedIntent;
                public Activity getActivity() { return activity; }
                public FragmentManager getFragmentManager() { return activity.getFragmentManager(); }
                public boolean isAdded() { return activity != null; }
                public void onCreate(Bundle state) {}
                public void onActivityResult(int request, int result, Intent data) {}
                public void onDestroy() {}
                public void startActivityForResult(Intent intent, int request) {
                    launches++;
                    launchedIntent = intent;
                }
            }
            """),
        Map.entry("android/app/FragmentManager.java", """
            package android.app;
            public class FragmentManager {
                private final Activity activity;
                private Fragment added;
                FragmentManager(Activity activity) { this.activity = activity; }
                public boolean isStateSaved() { return false; }
                public FragmentManager beginTransaction() { return this; }
                public FragmentManager add(Fragment fragment, String tag) { added = fragment; return this; }
                public void commitNow() {
                    added.activity = activity;
                    activity.picker = added;
                    activity.beforePickerCreate.accept(added);
                    added.onCreate(null);
                }
                public FragmentManager remove(Fragment fragment) { return this; }
                public int commitAllowingStateLoss() { return 0; }
            }
            """),
        Map.entry("android/content/Intent.java", """
            package android.content;
            import android.net.Uri;
            public class Intent {
                public static final String ACTION_OPEN_DOCUMENT = "open", CATEGORY_OPENABLE = "openable";
                public static final String EXTRA_ALLOW_MULTIPLE = "multiple";
                public static final int FLAG_GRANT_READ_URI_PERMISSION = 1;
                private final String action;
                private int flags;
                private boolean multiple;
                private Uri uri;
                private ClipData clip;
                public Intent(String action) { this.action = action; }
                public String getAction() { return action; }
                public Intent setType(String type) { return this; }
                public Intent addCategory(String category) { return this; }
                public Intent addFlags(int flags) { this.flags |= flags; return this; }
                public int getFlags() { return flags; }
                public Intent putExtra(String key, boolean value) {
                    if (!EXTRA_ALLOW_MULTIPLE.equals(key)) throw new AssertionError("unexpected extra");
                    multiple = value;
                    return this;
                }
                public boolean getBooleanExtra(String key, boolean fallback) {
                    return EXTRA_ALLOW_MULTIPLE.equals(key) ? multiple : fallback;
                }
                public Intent setData(Uri data) { uri = data; return this; }
                public Uri getData() { return uri; }
                public void setClipData(ClipData data) { clip = data; }
                public ClipData getClipData() { return clip; }
            }
            """),
        Map.entry("android/content/ClipData.java", """
            package android.content;
            import android.net.Uri;
            public class ClipData {
                public record Item(Uri uri) { public Uri getUri() { return uri; } }
                private final Item[] items;
                public ClipData(Item... items) { this.items = items; }
                public int getItemCount() { return items.length; }
                public Item getItemAt(int index) { return items[index]; }
            }
            """),
        Map.entry("android/content/pm/PackageManager.java", """
            package android.content.pm;
            public class PackageManager { public static final int PERMISSION_GRANTED = 0; }
            """),
        Map.entry("android/os/Process.java", """
            package android.os;
            public class Process {
                public static int myPid() { return 1; }
                public static int myUid() { return 2; }
            }
            """),
        Map.entry("android/content/ContentResolver.java", """
            package android.content;
            public class ContentResolver {
                public static final java.util.concurrent.CountDownLatch reading = new java.util.concurrent.CountDownLatch(1);
                public static final java.util.concurrent.CountDownLatch resume = new java.util.concurrent.CountDownLatch(1);
                public android.database.Cursor query(android.net.Uri uri, String[] columns, String s, String[] args, String sort) {
                    reading.countDown();
                    try {
                        if (!resume.await(2, java.util.concurrent.TimeUnit.SECONDS))
                            throw new AssertionError("copy did not resume");
                    } catch (InterruptedException interrupted) {
                        Thread.currentThread().interrupt();
                        throw new AssertionError(interrupted);
                    }
                    return new android.database.Cursor();
                }
                public java.io.InputStream openInputStream(android.net.Uri uri) {
                    return new java.io.ByteArrayInputStream("next document".getBytes(java.nio.charset.StandardCharsets.UTF_8));
                }
            }
            """),
        Map.entry("android/database/Cursor.java", """
            package android.database;
            public class Cursor implements AutoCloseable {
                public boolean moveToFirst() { return true; }
                public String getString(int n) { return "source.rss"; }
                public void close() {}
            }
            """),
        Map.entry("android/os/Handler.java", """
            package android.os;
            public class Handler {
                public Handler(Looper looper) {}
                public boolean post(Runnable callback) { callback.run(); return true; }
            }
            """),
        Map.entry("android/os/Looper.java", """
            package android.os;
            public class Looper { public static Looper getMainLooper() { return new Looper(); } }
            """),
        Map.entry("android/os/Bundle.java", "package android.os; public class Bundle {}"),
        Map.entry("android/net/Uri.java", """
            package android.net;
            public class Uri {
                public String getScheme() { return "content"; }
                public String getAuthority() { return "documents"; }
            }
            """),
        Map.entry("android/provider/OpenableColumns.java", """
            package android.provider;
            public interface OpenableColumns { String DISPLAY_NAME = "_display_name"; }
            """)
    );

    static final String CHECKS = """
        package app.cavetto.devhost;
        import android.app.Activity;
        import android.app.Fragment;
        import android.content.ClipData;
        import android.content.ContentResolver;
        import android.content.Intent;
        import android.net.Uri;
        import java.nio.file.Files;
        import java.nio.file.Path;
        import java.util.ArrayList;
        import java.util.List;
        import java.util.concurrent.LinkedBlockingQueue;
        import java.util.concurrent.TimeUnit;
        public class PickerChecks {
            record Receipt(long id, String path, boolean failed) {}
            static final LinkedBlockingQueue<Receipt> receipts = new LinkedBlockingQueue<>();
            static final java.util.Set<Long> pending = java.util.concurrent.ConcurrentHashMap.newKeySet();
            static boolean complete(long id, String path, boolean failed) {
                boolean accepted = pending.remove(id);
                receipts.add(new Receipt(id, path, failed));
                return accepted;
            }
            static void dispatch(long id, boolean open) throws Exception {
                var dispatch = DocumentPickerSession.class.getDeclaredMethod("dispatch", long.class, boolean.class);
                dispatch.setAccessible(true);
                check((boolean) dispatch.invoke(null, id, open), "dispatch failed");
            }
            static Fragment begin(Activity owner, long id) throws Exception {
                check(pending.add(id), "reused ticket");
                Fragment previous = owner.picker;
                dispatch(id, true);
                check(owner.picker != previous && owner.picker != null && owner.picker.launches == 1, "no picker launch");
                return owner.picker;
            }
            static Receipt take(long id) throws Exception {
                Receipt result = receipts.poll(2, TimeUnit.SECONDS);
                check(result != null && result.id() == id && !result.failed(), "missing or wrong terminal result for " + id);
                return result;
            }
            static void check(boolean ok, String message) {
                if (!ok) throw new AssertionError(message);
            }
            static void batchReceipts(Path cache) {
                Activity activity = new Activity(cache.toFile());
                Uri first = new Uri(), next = new Uri(), extra = new Uri();
                Intent picked = new Intent("returned").setData(extra);
                picked.setClipData(new ClipData(new ClipData.Item(next), new ClipData.Item(first),
                                                new ClipData.Item(next)));
                DocumentPickerResult cancelled = new DocumentPickerResult(true);
                Intent launch = cancelled.intent();
                check(Intent.ACTION_OPEN_DOCUMENT.equals(launch.getAction())
                      && launch.getFlags() == Intent.FLAG_GRANT_READ_URI_PERMISSION
                      && launch.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false),
                      "batch launch did not opt into read-only SAF multi-select");
                activity.canRead = uri -> { throw new AssertionError("cancellation checked a URI"); };
                var back = cancelled.take(activity, Activity.RESULT_CANCELED, picked);
                check(back.status == DocumentPickerResult.Status.CANCELLED && back.documents.isEmpty(),
                      "cancelled batch returned provisional URI data");
                check(cancelled.take(activity, Activity.RESULT_OK, picked) == null, "late success after Back");

                DocumentPickerResult old = new DocumentPickerResult(true);
                old.retire();
                check(old.take(activity, Activity.RESULT_OK, picked) == null, "retired request returned URI data");

                List<Uri> checked = new ArrayList<>();
                activity.canRead = uri -> { checked.add(uri); return true; };
                DocumentPickerResult current = new DocumentPickerResult(true);
                var selected = current.take(activity, Activity.RESULT_OK, picked);
                check(selected.status == DocumentPickerResult.Status.SELECTED
                      && selected.documents.equals(List.of(next, first, next))
                      && checked.equals(selected.documents), "batch reordered, appended or collapsed ClipData");
                check(current.take(activity, Activity.RESULT_OK, picked) == null
                      && current.take(activity, Activity.RESULT_CANCELED, null) == null,
                      "success returned a second receipt");

                // Simulate revocation before the repeated URI is checked again.
                checked.clear();
                activity.canRead = uri -> { checked.add(uri); return checked.size() < 3; };
                DocumentPickerResult revoked = new DocumentPickerResult(true);
                var denied = revoked.take(activity, Activity.RESULT_OK, picked);
                check(checked.equals(List.of(next, first, next))
                      && denied.status == DocumentPickerResult.Status.FAILED && denied.documents.isEmpty(),
                      "revoked grant returned a partial batch");
                activity.canRead = uri -> true;
                check(revoked.take(activity, Activity.RESULT_OK, picked) == null,
                      "restored grant revived a terminated request");

                var one = new DocumentPickerResult(true).take(activity, Activity.RESULT_OK,
                                                              new Intent("returned").setData(first));
                check(one.status == DocumentPickerResult.Status.SELECTED
                      && one.documents.equals(List.of(first)), "single-item batch fallback");
                picked.setClipData(new ClipData(new ClipData.Item(first), new ClipData.Item(null)));
                var bad = new DocumentPickerResult(true).take(activity, Activity.RESULT_OK, picked);
                check(bad.status == DocumentPickerResult.Status.FAILED && bad.documents.isEmpty(),
                      "malformed ClipData fell back to getData");
                System.out.println("PASS controlled SAF batch receipts, grants, order and late returns");
            }
            static void injectMultiSelect(Fragment fragment) {
                // This is a fixture-only mode: production dispatch can open only a single selector.
                try {
                    var receipt = DocumentPickerSession.class.getDeclaredField("resultReceipt");
                    receipt.setAccessible(true);
                    receipt.set(fragment, new DocumentPickerResult(true));
                } catch (ReflectiveOperationException failure) {
                    throw new AssertionError("could not inject multi-select before onCreate", failure);
                }
            }
            public static void crossInstance(Path cache) throws Exception {
                Path oldCache = Files.createDirectory(cache.resolve("old"));
                Activity previous = new Activity(oldCache.toFile());
                previous.beforePickerCreate = PickerChecks::injectMultiSelect;
                DocumentPickerSession.attach(previous);
                Fragment old = begin(previous, 101);
                check(old.launchedIntent.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false),
                      "test did not launch the old request in multi-select mode");

                Path newCache = Files.createDirectory(cache.resolve("new"));
                Activity replacement = new Activity(newCache.toFile());
                DocumentPickerSession.attach(replacement);
                check(take(101).path() == null && !pending.contains(101L) && receipts.isEmpty(),
                      "retirement must cancel the original ticket once, with no path");
                Fragment current = begin(replacement, 102);
                check(!current.launchedIntent.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false),
                      "the replacement's ordinary selector inherited multi-select mode");

                int[] oldPayloadReads = {0};
                Intent late = new Intent("old multi-select") {
                    @Override public ClipData getClipData() {
                        oldPayloadReads[0]++;
                        return super.getClipData();
                    }
                    @Override public Uri getData() {
                        oldPayloadReads[0]++;
                        return super.getData();
                    }
                };
                late.setClipData(new ClipData(new ClipData.Item(new Uri()), new ClipData.Item(new Uri())));
                old.onActivityResult(1, Activity.RESULT_OK, late);
                old.onActivityResult(1, Activity.RESULT_OK, late);
                old.onActivityResult(1, Activity.RESULT_CANCELED, null);
                old.onDestroy();
                dispatch(101, false);
                check(oldPayloadReads[0] == 0 && receipts.isEmpty() && pending.contains(102L),
                      "late multi-select touched its payload, delivered a receipt, or consumed the new ticket");
                check(Files.notExists(oldCache.resolve("cavetto-saf"))
                      && Files.notExists(newCache.resolve("cavetto-saf")), "late multi-select staged a file");
                System.out.println("PASS old multi-select retired: one cancellation, zero late receipts or reads");

                current.onActivityResult(1, Activity.RESULT_OK, new Intent("new single-select").setData(new Uri()));
                try {
                    check(ContentResolver.reading.await(2, TimeUnit.SECONDS), "the new selection did not start copying");
                    old.onActivityResult(1, Activity.RESULT_OK, late);
                    current.onActivityResult(1, Activity.RESULT_CANCELED, null);
                    check(oldPayloadReads[0] == 0 && pending.contains(102L) && receipts.isEmpty(),
                          "duplicate callbacks interfered with the new copy");
                } finally {
                    ContentResolver.resume.countDown();
                }
                Receipt accepted = take(102);
                Path selected = Path.of(accepted.path());
                check(selected.startsWith(newCache.resolve("cavetto-saf"))
                      && Files.readString(selected).equals("next document"),
                      "the replacement did not receive its own single file");
                current.onActivityResult(1, Activity.RESULT_OK, new Intent("duplicate").setData(new Uri()));
                dispatch(102, false);
                check(!pending.contains(102L) && receipts.isEmpty()
                      && Files.notExists(selected) && Files.notExists(selected.getParent()),
                      "the replacement delivered twice or failed to release its allocation");
                System.out.println("PASS replacement single-select: one correct receipt and clean release");
            }
            public static void run(Path cache) throws Exception {
                batchReceipts(cache);
                Activity first = new Activity(cache.toFile());
                DocumentPickerSession.attach(first);
                Fragment old = begin(first, 1);
                Activity next = new Activity(cache.toFile());
                DocumentPickerSession.attach(next);
                old.onDestroy();
                check(!pending.contains(1L), "reattach left the original ticket pending and the Reader unable to open again");
                check(take(1).path() == null, "expected rebind cancellation");
                Fragment after = begin(next, 2);
                old.onActivityResult(1, Activity.RESULT_OK, new Intent("old").setData(new Uri()));
                old.onActivityResult(1, Activity.RESULT_CANCELED, null);
                dispatch(1, false);
                check(pending.contains(2L), "old result consumed the new ticket");
                check(!after.launchedIntent.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false),
                      "legacy single-select launched as multi-select");
                Intent single = new Intent("new").setData(new Uri());
                single.setClipData(new ClipData(new ClipData.Item(null)));
                after.onActivityResult(1, Activity.RESULT_OK, single);
                try {
                    check(ContentResolver.reading.await(2, TimeUnit.SECONDS), "selected document did not start copying");
                    after.onActivityResult(1, Activity.RESULT_CANCELED, null);
                    check(pending.contains(2L) && receipts.isEmpty(), "duplicate result cancelled the active copy");
                } finally {
                    ContentResolver.resume.countDown();
                }
                Receipt selected = take(2);
                check(Files.readString(Path.of(selected.path())).equals("next document"), "selected contents");
                Activity resumed = new Activity(cache.toFile());
                DocumentPickerSession.attach(resumed);
                after.onActivityResult(1, Activity.RESULT_CANCELED, null);
                after.onDestroy();
                check(Files.exists(Path.of(selected.path())), "rebind removed the delivered file before Rust consumed it");
                dispatch(2, false);
                check(Files.notExists(Path.of(selected.path())), "Rust cleanup left the staged file behind");
                check(receipts.isEmpty(), "duplicate terminal receipt");
                Fragment back = begin(resumed, 3);
                back.onActivityResult(1, Activity.RESULT_CANCELED, null);
                back.onDestroy();
                check(take(3).path() == null && receipts.isEmpty(), "Back did not cancel once");
                Fragment destroyed = begin(resumed, 4);
                destroyed.onDestroy();
                DocumentPickerSession.attach(new Activity(cache.toFile()));
                check(take(4).path() == null && receipts.isEmpty(), "destroy before attach did not cancel once");
                System.out.println("PASS controlled SAF rebind, old returns, next selection, Back and destroy-first");
            }
        }
        """;
}
