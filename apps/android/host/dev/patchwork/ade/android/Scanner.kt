package dev.patchwork.ade.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import android.view.TextureView
import kotlin.math.max

/**
 * The back camera's picture, for reading the pairing code. Each picture's brightness goes to
 * Rust, which looks for the code in it.
 */
class Scanner(cx: Context) : TextureView(cx), TextureView.SurfaceTextureListener {
    private var thread: HandlerThread? = null
    private var handler: Handler? = null
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var sensorOrientation = 90
    private var sent = 0L
    private var stopped = false

    init {
        surfaceTextureListener = this
    }

    override fun onConfigurationChanged(newConfig: Configuration?) {
        super.onConfigurationChanged(newConfig)
        post { fit(width, height) }
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, w: Int, h: Int) {
        start()
    }

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, w: Int, h: Int) {
        fit(w, h)
    }

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        stop()
        return true
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {}

    fun start() {
        stopped = false
        val activity = context as PatchworkActivity
        if (activity.checkSelfPermission(Manifest.permission.CAMERA) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            activity.askCamera(this)
            return
        }
        if (camera != null || !isAvailable) {
            return
        }
        val manager = activity.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        try {
            val id = back(manager)
            if (id == null) {
                refuse()
                return
            }
            sensorOrientation =
                manager
                    .getCameraCharacteristics(id)
                    .get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
            val started = HandlerThread("Scanner")
            thread = started
            started.start()
            handler = Handler(started.looper)
            val images = ImageReader.newInstance(WIDTH, HEIGHT, ImageFormat.YUV_420_888, 2)
            reader = images
            images.setOnImageAvailableListener({ source -> picture(source) }, handler)
            manager.openCamera(
                id,
                object : CameraDevice.StateCallback() {
                    override fun onOpened(device: CameraDevice) {
                        if (stopped) {
                            device.close()
                            return
                        }
                        camera = device
                        preview()
                    }

                    override fun onDisconnected(device: CameraDevice) {
                        device.close()
                        camera = null
                    }

                    override fun onError(device: CameraDevice, error: Int) {
                        device.close()
                        camera = null
                        refuse()
                    }
                },
                handler,
            )
        } catch (failed: CameraAccessException) {
            Log.w("Patchwork", "the camera did not open", failed)
            refuse()
        } catch (failed: SecurityException) {
            Log.w("Patchwork", "the camera did not open", failed)
            refuse()
        }
    }

    fun refuse() {
        try {
            Loom.nativeCamera(null, 0, 0)
        } catch (notYet: UnsatisfiedLinkError) {
            Log.w("Patchwork", "the guest is not running")
        }
    }

    private fun preview() {
        val texture = surfaceTexture
        val device = camera
        val images = reader
        if (texture == null || device == null || images == null) {
            return
        }
        texture.setDefaultBufferSize(WIDTH, HEIGHT)
        val surface = Surface(texture)
        post { fit(width, height) }
        try {
            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
            request.addTarget(surface)
            request.addTarget(images.surface)
            request.set(
                CaptureRequest.CONTROL_AF_MODE,
                CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE,
            )
            device.createCaptureSession(
                listOf(surface, images.surface),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(configured: CameraCaptureSession) {
                        if (camera == null) {
                            return
                        }
                        session = configured
                        try {
                            configured.setRepeatingRequest(request.build(), null, handler)
                        } catch (failed: CameraAccessException) {
                            Log.w("Patchwork", "the camera preview did not start", failed)
                        } catch (failed: IllegalStateException) {
                            Log.w("Patchwork", "the camera preview did not start", failed)
                        }
                    }

                    override fun onConfigureFailed(failed: CameraCaptureSession) {
                        refuse()
                    }
                },
                handler,
            )
        } catch (failed: CameraAccessException) {
            Log.w("Patchwork", "the camera preview did not start", failed)
        } catch (failed: IllegalStateException) {
            Log.w("Patchwork", "the camera preview did not start", failed)
        }
    }

    private fun fit(w: Int, h: Int) {
        if (w == 0 || h == 0) {
            return
        }
        val rotation = display?.rotation ?: Surface.ROTATION_0
        val sensorSwapped = sensorOrientation == 90 || sensorOrientation == 270
        val rot0W = (if (sensorSwapped) HEIGHT else WIDTH).toFloat()
        val rot0H = (if (sensorSwapped) WIDTH else HEIGHT).toFloat()
        val (rotateDeg, targetW, targetH) =
            when (rotation) {
                Surface.ROTATION_90 -> Triple(-90f, rot0H, rot0W)
                Surface.ROTATION_180 -> Triple(180f, rot0W, rot0H)
                Surface.ROTATION_270 -> Triple(90f, rot0H, rot0W)
                else -> Triple(0f, rot0W, rot0H)
            }
        val cx = w / 2f
        val cy = h / 2f
        val scale = max(w.toFloat() / targetW, h.toFloat() / targetH)
        val matrix = Matrix()
        matrix.setScale(rot0W / w, rot0H / h, cx, cy)
        if (rotateDeg != 0f) {
            matrix.postRotate(rotateDeg, cx, cy)
        }
        matrix.postScale(scale, scale, cx, cy)
        setTransform(matrix)
    }

    private fun picture(source: ImageReader) {
        val image = source.acquireLatestImage() ?: return
        try {
            val now = SystemClock.uptimeMillis()
            if (now - sent < EVERY_MS) {
                return
            }
            sent = now
            val plane = image.planes[0]
            val buffer = plane.buffer
            val stride = plane.rowStride
            val w = image.width
            val h = image.height
            val luma = ByteArray(w * h)
            for (row in 0 until h) {
                buffer.position(row * stride)
                buffer.get(luma, row * w, w)
            }
            Loom.nativeCamera(luma, w, h)
        } catch (failed: RuntimeException) {
            Log.w("Patchwork", "a camera picture was not read", failed)
        } catch (failed: UnsatisfiedLinkError) {
            Log.w("Patchwork", "a camera picture was not read", failed)
        } finally {
            image.close()
        }
    }

    fun stop() {
        stopped = true
        session?.let {
            it.close()
            session = null
        }
        camera?.let {
            it.close()
            camera = null
        }
        reader?.let {
            it.close()
            reader = null
        }
        thread?.let {
            it.quitSafely()
            thread = null
        }
    }

    private companion object {
        private const val WIDTH = 640
        private const val HEIGHT = 480
        private const val EVERY_MS = 120L

        private fun back(manager: CameraManager): String? {
            var first: String? = null
            for (id in manager.cameraIdList) {
                if (first == null) {
                    first = id
                }
                val facing = manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING)
                if (facing != null && facing == CameraCharacteristics.LENS_FACING_BACK) {
                    return id
                }
            }
            return first
        }
    }
}
