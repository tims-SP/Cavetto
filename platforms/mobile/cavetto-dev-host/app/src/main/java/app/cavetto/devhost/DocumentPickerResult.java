package app.cavetto.devhost;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Process;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** One Android picker request, used on its Activity's main thread. */
final class DocumentPickerResult {
    enum Status { SELECTED, CANCELLED, FAILED }

    static final class Receipt {
        final Status status;
        final List<Uri> documents;

        private Receipt(Status status, List<Uri> documents) {
            this.status = status;
            this.documents = documents;
        }
    }

    private final boolean multiple;
    private boolean settled;

    DocumentPickerResult(boolean multiple) {
        this.multiple = multiple;
    }

    Intent intent() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("*/*")
                .addCategory(Intent.CATEGORY_OPENABLE).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (multiple) intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        return intent;
    }

    Receipt take(Activity activity, int result, Intent data) {
        if (settled) return null;
        settled = true;
        if (result == Activity.RESULT_CANCELED) return new Receipt(Status.CANCELLED, Collections.emptyList());
        if (result != Activity.RESULT_OK || data == null) return new Receipt(Status.FAILED, Collections.emptyList());

        ClipData clip = multiple ? data.getClipData() : null;
        List<Uri> documents = new ArrayList<>();
        if (clip == null) {
            documents.add(data.getData());
        } else {
            for (int index = 0; index < clip.getItemCount(); index++) {
                documents.add(clip.getItemAt(index).getUri());
            }
        }
        if (documents.isEmpty()) return new Receipt(Status.FAILED, Collections.emptyList());
        for (Uri document : documents) {
            if (!isContent(document) || (multiple && !canRead(activity, document))) {
                return new Receipt(Status.FAILED, Collections.emptyList());
            }
        }
        return new Receipt(Status.SELECTED, Collections.unmodifiableList(documents));
    }

    void retire() {
        settled = true;
    }

    private static boolean isContent(Uri uri) {
        return uri != null && "content".equals(uri.getScheme());
    }

    private static boolean canRead(Activity activity, Uri uri) {
        if (activity == null || uri.getAuthority() == null || uri.getAuthority().isEmpty()) return false;
        try {
            // Check current URI read permission. A later provider read must handle its own failure.
            return activity.checkUriPermission(uri, Process.myPid(), Process.myUid(),
                    Intent.FLAG_GRANT_READ_URI_PERMISSION) == PackageManager.PERMISSION_GRANTED;
        } catch (SecurityException denied) {
            return false;
        }
    }
}
