package dev.nimbeam.phone;

import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.net.Uri;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Matrix;
import android.media.ExifInterface;
import android.provider.MediaStore;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import android.os.Bundle;
import android.os.Process;
import dev.cpui.CpuiActivity;

/** The window of the app, which also takes links and the back gesture. */
public class MainActivity extends CpuiActivity {
    /** The link that opened the app, until native code takes it. */
    private String link;

    /** Whether CPUI has something to close. */
    private boolean popup;

    /** Whether the page has another one behind it. */
    private boolean deep;

    @Override
    protected void onCreate(Bundle state) {
        // A restored activity still has the link that once opened it.
        if (state == null) {
            keep(getIntent());
        }
        super.onCreate(state);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        keep(intent);
    }

    /** The native main loop runs as long as the process, so a new window needs a new process. */
    @Override
    protected void onDestroy() {
        Process.killProcess(Process.myPid());
        super.onDestroy();
    }

    private synchronized void keep(Intent intent) {
        boolean history = (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
        if (Intent.ACTION_VIEW.equals(intent.getAction()) && !history) {
            link = intent.getDataString();
        }
    }

    /** Called from native code. */
    public synchronized String takeLink() {
        String taken = link;
        link = null;
        return taken;
    }

    /** Called from native code. */
    public void setDeep(boolean on) {
        runOnUiThread(() -> {
            deep = on;
            super.setBackHandled(popup || deep);
        });
    }

    @Override
    public void setBackHandled(boolean on) {
        runOnUiThread(() -> {
            popup = on;
            super.setBackHandled(popup || deep);
        });
    }

    /** Opens an address in the browser. Called from native code. */
    public void open(String address) {
        runOnUiThread(() -> {
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(address)));
            } catch (ActivityNotFoundException e) {
                // A phone without a browser has nothing to open the address with.
            }
        });
    }

    private static native void photo(byte[] jpeg, byte[] preview);
    private int limit;

    public void pick(int count) {
        System.loadLibrary("nimbeam_phone");
        runOnUiThread(() -> {
            limit = count;
            Intent picker = new Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*");
            if (limit > 1) picker.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, limit);
            try {
                startActivityForResult(picker, 1);
            } catch (ActivityNotFoundException e) {
                Intent files = new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("image/*")
                    .addCategory(Intent.CATEGORY_OPENABLE).putExtra(Intent.EXTRA_ALLOW_MULTIPLE, limit > 1);
                try {
                    startActivityForResult(files, 1);
                } catch (ActivityNotFoundException missing) {
                    photo(null, null);
                }
            }
        });
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        super.onActivityResult(code, result, data);
        if (code != 1) return;
        new Thread(() -> {
            try {
                if (result != RESULT_OK || data == null) return;
                android.content.ClipData clips = data.getClipData();
                int n = clips == null ? 1 : Math.min(limit, clips.getItemCount());
                for (int i = 0; i < n; i++) {
                    try {
                        readPhoto(clips == null ? data.getData() : clips.getItemAt(i).getUri());
                    } catch (IOException | RuntimeException e) {
                        photo(new byte[0], new byte[0]);
                    }
                }
            } finally {
                photo(null, null);
            }
        }).start();
    }

    private void readPhoto(Uri uri) throws IOException {
        if (uri == null || !"content".equals(uri.getScheme())) throw new IOException();
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inJustDecodeBounds = true;
        try (InputStream stream = getContentResolver().openInputStream(uri)) {
            BitmapFactory.decodeStream(stream, null, opts);
        }
        int side = Math.max(opts.outWidth, opts.outHeight);
        if (side <= 0) throw new IOException();
        opts.inJustDecodeBounds = false;
        opts.inSampleSize = 1;
        while (side / opts.inSampleSize >= 4096) opts.inSampleSize *= 2;
        int direction;
        try (InputStream stream = getContentResolver().openInputStream(uri)) {
            direction = new ExifInterface(stream).getAttributeInt(ExifInterface.TAG_ORIENTATION, 1);
        }
        Bitmap source;
        try (InputStream stream = getContentResolver().openInputStream(uri)) {
            source = BitmapFactory.decodeStream(stream, null, opts);
        }
        if (source == null) throw new IOException();
        int w = source.getWidth(), h = source.getHeight();
        float scale = Math.min(1f, 2048f / Math.max(w, h));
        Matrix transform = new Matrix();
        boolean flip = direction == 2 || direction == 4 || direction == 5 || direction == 7;
        transform.setScale(flip ? -scale : scale, scale);
        if (direction == 3 || direction == 4) transform.postRotate(180);
        if (direction == 5 || direction == 8) transform.postRotate(-90);
        if (direction == 6 || direction == 7) transform.postRotate(90);
        Bitmap image = Bitmap.createBitmap(source, 0, 0, w, h, transform, true);
        if (image != source) source.recycle();
        ByteArrayOutputStream jpeg = new ByteArrayOutputStream();
        image.compress(Bitmap.CompressFormat.JPEG, 88, jpeg);
        Bitmap preview = android.media.ThumbnailUtils.extractThumbnail(image, 144, 144);
        ByteArrayOutputStream png = new ByteArrayOutputStream();
        preview.compress(Bitmap.CompressFormat.PNG, 100, png);
        photo(jpeg.toByteArray(), png.toByteArray());
        image.recycle();
        preview.recycle();
    }
}
