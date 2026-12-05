package dev.patchwork.ade.android;

import android.Manifest;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.SystemClock;
import android.util.Log;
import android.view.Surface;
import android.view.TextureView;
import java.nio.ByteBuffer;
import java.util.Arrays;

/**
 * The back camera's picture, for reading the pairing code. Each picture's brightness goes to
 * Rust, which looks for the code in it.
 */
final class Scanner extends TextureView implements TextureView.SurfaceTextureListener {
    private static final int WIDTH = 640;
    private static final int HEIGHT = 480;
    private static final long EVERY_MS = 120;

    private HandlerThread thread;
    private Handler handler;
    private CameraDevice camera;
    private CameraCaptureSession session;
    private ImageReader reader;
    private long sent;
    private boolean stopped;

    Scanner(Context cx) {
        super(cx);
        setSurfaceTextureListener(this);
    }

    @Override
    public void onSurfaceTextureAvailable(SurfaceTexture texture, int w, int h) {
        start();
    }

    @Override
    public void onSurfaceTextureSizeChanged(SurfaceTexture texture, int w, int h) {
        fit(w, h);
    }

    @Override
    public boolean onSurfaceTextureDestroyed(SurfaceTexture texture) {
        stop();
        return true;
    }

    @Override
    public void onSurfaceTextureUpdated(SurfaceTexture texture) {}

    void start() {
        stopped = false;
        PatchworkActivity activity = (PatchworkActivity) getContext();
        if (activity.checkSelfPermission(Manifest.permission.CAMERA)
                != PackageManager.PERMISSION_GRANTED) {
            activity.askCamera(this);
            return;
        }
        if (camera != null || !isAvailable()) {
            return;
        }
        CameraManager manager = (CameraManager) activity.getSystemService(Context.CAMERA_SERVICE);
        try {
            String id = back(manager);
            if (id == null) {
                refuse();
                return;
            }
            thread = new HandlerThread("Scanner");
            thread.start();
            handler = new Handler(thread.getLooper());
            reader = ImageReader.newInstance(WIDTH, HEIGHT, ImageFormat.YUV_420_888, 2);
            reader.setOnImageAvailableListener(this::picture, handler);
            manager.openCamera(
                    id,
                    new CameraDevice.StateCallback() {
                        @Override
                        public void onOpened(CameraDevice device) {
                            if (stopped) {
                                device.close();
                                return;
                            }
                            camera = device;
                            preview();
                        }

                        @Override
                        public void onDisconnected(CameraDevice device) {
                            device.close();
                            camera = null;
                        }

                        @Override
                        public void onError(CameraDevice device, int error) {
                            device.close();
                            camera = null;
                            refuse();
                        }
                    },
                    handler);
        } catch (CameraAccessException | SecurityException failed) {
            Log.w("Patchwork", "the camera did not open", failed);
            refuse();
        }
    }

    void refuse() {
        try {
            Loom.nativeCamera(null, 0, 0);
        } catch (UnsatisfiedLinkError notYet) {
            Log.w("Patchwork", "the guest is not running");
        }
    }

    private static String back(CameraManager manager) throws CameraAccessException {
        String first = null;
        for (String id : manager.getCameraIdList()) {
            if (first == null) {
                first = id;
            }
            Integer facing = manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
            if (facing != null && facing == CameraCharacteristics.LENS_FACING_BACK) {
                return id;
            }
        }
        return first;
    }

    private void preview() {
        SurfaceTexture texture = getSurfaceTexture();
        if (texture == null || camera == null) {
            return;
        }
        texture.setDefaultBufferSize(WIDTH, HEIGHT);
        Surface surface = new Surface(texture);
        post(() -> fit(getWidth(), getHeight()));
        try {
            CaptureRequest.Builder request =
                    camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            request.addTarget(surface);
            request.addTarget(reader.getSurface());
            request.set(
                    CaptureRequest.CONTROL_AF_MODE,
                    CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
            camera.createCaptureSession(
                    Arrays.asList(surface, reader.getSurface()),
                    new CameraCaptureSession.StateCallback() {
                        @Override
                        public void onConfigured(CameraCaptureSession configured) {
                            if (camera == null) {
                                return;
                            }
                            session = configured;
                            try {
                                configured.setRepeatingRequest(request.build(), null, handler);
                            } catch (CameraAccessException | IllegalStateException failed) {
                                Log.w("Patchwork", "the camera preview did not start", failed);
                            }
                        }

                        @Override
                        public void onConfigureFailed(CameraCaptureSession failed) {
                            refuse();
                        }
                    },
                    handler);
        } catch (CameraAccessException | IllegalStateException failed) {
            Log.w("Patchwork", "the camera preview did not start", failed);
        }
    }

    private void fit(int w, int h) {
        if (w == 0 || h == 0) {
            return;
        }
        Matrix matrix = new Matrix();
        float cx = w / 2f;
        float cy = h / 2f;
        float scale = Math.max((float) w / HEIGHT, (float) h / WIDTH);
        matrix.setScale(HEIGHT * scale / w, WIDTH * scale / h, cx, cy);
        setTransform(matrix);
    }

    private void picture(ImageReader source) {
        Image image = source.acquireLatestImage();
        if (image == null) {
            return;
        }
        try {
            long now = SystemClock.uptimeMillis();
            if (now - sent < EVERY_MS) {
                return;
            }
            sent = now;
            Image.Plane plane = image.getPlanes()[0];
            ByteBuffer buffer = plane.getBuffer();
            int stride = plane.getRowStride();
            int w = image.getWidth();
            int h = image.getHeight();
            byte[] luma = new byte[w * h];
            for (int row = 0; row < h; row++) {
                buffer.position(row * stride);
                buffer.get(luma, row * w, w);
            }
            Loom.nativeCamera(luma, w, h);
        } catch (RuntimeException | UnsatisfiedLinkError failed) {
            Log.w("Patchwork", "a camera picture was not read", failed);
        } finally {
            image.close();
        }
    }

    void stop() {
        stopped = true;
        if (session != null) {
            session.close();
            session = null;
        }
        if (camera != null) {
            camera.close();
            camera = null;
        }
        if (reader != null) {
            reader.close();
            reader = null;
        }
        if (thread != null) {
            thread.quitSafely();
            thread = null;
        }
    }
}
